//! Only the owner can approve an executable recipe. Never execute an imported record.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Component, Path},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use zhifu_core::{Record, atomic, hash_reader, sensitive, sha, valid_hash};

#[derive(Subcommand)]
pub enum ReproduceCmd {
    /// Pin an owner-reviewed file, local image, input hashes and limits
    Approve {
        name: String,
        #[arg(long)]
        file: PathBuf,
    },
    Revoke {
        name: String,
    },
    List,
    Run {
        name: String,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lean {
    file: String,
    theorem: String,
    #[serde(default)]
    allow_axioms: Vec<String>,
}
fn one() -> u32 {
    1
}
fn memory() -> u32 {
    512
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    project: String,
    image: String,
    #[serde(default)]
    command: Vec<String>,
    #[serde(default)]
    inputs: Vec<String>,
    #[serde(default = "one")]
    minutes: u32,
    #[serde(default = "memory")]
    memory_mib: u32,
    #[serde(default = "one")]
    cpus: u32,
    #[serde(default)]
    seconds: Option<u32>,
    #[serde(default)]
    expect: Option<String>,
    #[serde(default)]
    lean: Option<Lean>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    schema: u32,
    name: String,
    file: PathBuf,
    digest: String,
    image_id: String,
    inputs: BTreeMap<String, String>,
    recipe: Recipe,
}

fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'_' | b'-'))
}
fn local_docker() -> Result<String> {
    let endpoint = if let Ok(s) = std::env::var("DOCKER_HOST") {
        s
    } else {
        let out = Command::new("docker")
            .args([
                "context",
                "inspect",
                "--format",
                "{{.Endpoints.docker.Host}}",
            ])
            .output()?;
        ensure!(out.status.success(), "Docker context unavailable");
        String::from_utf8(out.stdout)?.trim().to_owned()
    };
    ensure!(
        endpoint.starts_with("unix:///") || endpoint.starts_with("npipe:////./pipe/"),
        "only local Docker engines are permitted"
    );
    Ok(endpoint)
}
fn docker(host: &str) -> Command {
    let mut c = Command::new("docker");
    c.env_remove("DOCKER_CONTEXT")
        .env_remove("DOCKER_HOST")
        .arg("--host")
        .arg(host);
    c
}
fn image(host: &str, name: &str) -> Result<String> {
    ensure!(
        !name.starts_with('-') && !name.is_empty() && !name.contains(char::is_whitespace),
        "invalid image name"
    );
    let out = docker(host)
        .args(["image", "inspect", "--format", "{{.Id}}", name])
        .output()?;
    let id = String::from_utf8(out.stdout)?.trim().to_owned();
    ensure!(
        out.status.success() && id.strip_prefix("sha256:").is_some_and(valid_hash),
        "approved image must exist locally"
    );
    Ok(id)
}
fn validate(r: &Recipe) -> Result<()> {
    ensure!(
        !r.project.is_empty()
            && !sensitive(&r.project)
            && !r.project.contains(['\\', '/'])
            && r.project.len() <= 180,
        "invalid project"
    );
    ensure!(
        (1..=120).contains(&r.minutes)
            && (1..=16).contains(&r.cpus)
            && (64..=32768).contains(&r.memory_mib)
            && r.seconds.is_none_or(|s| s > 0 && s <= r.minutes * 60),
        "invalid resource budget"
    );
    ensure!(
        r.inputs.len() <= 1024
            && r.command.len() <= 128
            && r.command
                .iter()
                .all(|arg| arg.len() <= 8192 && !arg.contains('\0') && !sensitive(arg)),
        "invalid input list or command"
    );
    ensure!(
        r.expect
            .as_ref()
            .is_none_or(|s| !s.trim().is_empty() && s.len() < 2048),
        "invalid success condition"
    );
    if let Some(lean) = &r.lean {
        let valid = |s: &str| {
            s.split('.').all(|part| {
                !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_')
            })
        };
        ensure!(
            r.command.is_empty()
                && r.inputs.contains(&lean.file)
                && lean.file.ends_with(".lean")
                && valid(&lean.theorem)
                && lean
                    .allow_axioms
                    .iter()
                    .all(|ax| valid(ax) && ax != "sorryAx"),
            "Lean requires a named theorem and a declared .lean file"
        );
    } else {
        ensure!(
            r.command
                .first()
                .is_some_and(|s| !s.is_empty() && !s.starts_with('-')),
            "executable required"
        );
    }
    Ok(())
}
fn inputs(root: &Path, r: &Recipe, destination: Option<&Path>) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    let mut total = 0u64;
    for rel in &r.inputs {
        let path = Path::new(rel);
        ensure!(
            !rel.is_empty()
                && rel != "ZhifuCheck.lean"
                && !rel.contains([':', ',', '\\'])
                && path.components().all(|c| matches!(c, Component::Normal(_)))
                && !hashes.contains_key(rel),
            "unsafe or duplicate recipe input"
        );
        let mut src = root.to_path_buf();
        for part in path.components() {
            src.push(part);
            ensure!(
                !fs::symlink_metadata(&src)?.is_symlink(),
                "recipe inputs may not follow symlinks"
            );
        }
        let actual = src.canonicalize()?;
        ensure!(
            actual.starts_with(root) && actual.is_file(),
            "input outside recipe directory"
        );
        total = total
            .checked_add(actual.metadata()?.len())
            .context("input size")?;
        ensure!(total <= 1024 * 1024 * 1024, "inputs exceed 1 GiB");
        let checksum = if let Some(dest) = destination {
            let to = dest.join(rel);
            fs::create_dir_all(to.parent().unwrap())?;
            let mut output = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&to)?;
            std::io::copy(&mut fs::File::open(&actual)?, &mut output)?;
            drop(output);
            hash_reader(fs::File::open(to)?)?
        } else {
            hash_reader(fs::File::open(actual)?)?
        };
        hashes.insert(rel.clone(), checksum);
    }
    Ok(hashes)
}
fn grants(v: &Vault) -> PathBuf {
    v.root.join("local/verification/grants")
}
fn grant(v: &Vault, name: &str) -> Result<Grant> {
    ensure!(valid_name(name), "invalid recipe name");
    let g: Grant = serde_json::from_slice(
        &fs::read(grants(v).join(format!("{name}.json"))).context("recipe not authorized")?,
    )?;
    ensure!(g.schema == 1 && g.name == name, "unsupported recipe grant");
    validate(&g.recipe)?;
    Ok(g)
}
pub fn scheduled(v: &Vault, name: &str, project: Option<&str>, minutes: u32) -> Result<()> {
    let g = grant(v, name)?;
    ensure!(
        project.is_none_or(|p| p == g.recipe.project) && g.recipe.minutes <= minutes,
        "recipe scope or deadline does not match"
    );
    Ok(())
}
fn approve(v: &Vault, name: String, file: PathBuf) -> Result<Value> {
    ensure!(valid_name(&name), "invalid recipe name");
    let file = file.canonicalize()?;
    ensure!(
        file.metadata()?.len() <= 131072 && !file.starts_with(v.root.canonicalize()?),
        "choose a reviewed recipe outside the vault"
    );
    let bytes = fs::read(&file)?;
    let recipe: Recipe = serde_json::from_slice(&bytes)?;
    validate(&recipe)?;
    let g = Grant {
        schema: 1,
        name: name.clone(),
        digest: sha(&bytes),
        image_id: image(&local_docker()?, &recipe.image)?,
        inputs: inputs(file.parent().unwrap(), &recipe, None)?,
        recipe,
        file,
    };
    atomic(
        &grants(v).join(format!("{name}.json")),
        serde_json::to_vec(&g)?,
    )?;
    Ok(
        json!({"name":name,"digest":g.digest,"image_id":g.image_id,"inputs":g.inputs,"authorized":true}),
    )
}
fn list(v: &Vault) -> Result<Value> {
    let mut recipes = vec![];
    let dir = grants(v);
    if dir.try_exists()? {
        for file in fs::read_dir(dir)? {
            let p = file?.path();
            if p.extension().is_none_or(|s| s != "json") {
                continue;
            }
            let g = grant(v, p.file_stem().unwrap().to_str().context("invalid name")?)?;
            recipes.push(json!({"name":g.name,"project":g.recipe.project,"image":g.recipe.image,"image_id":g.image_id,"command":g.recipe.command,"minutes":g.recipe.minutes,"lean":g.recipe.lean,"inputs":g.inputs.len(),"digest":g.digest}));
        }
    }
    let mut runs:Vec<_>=v.records()?.into_iter().filter(|r|r.kind=="verification"&&r.params.contains_key("recipe")).map(|r|json!({"name":r.params["recipe"],"status":r.status,"observed":r.observed,"summary":r.summary,"id":r.id()})).collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r["observed"].as_str().unwrap_or_default().to_owned()));
    Ok(json!({"recipes":recipes,"runs":runs}))
}
fn verdict(recipe: &Recipe, stdout: &str) -> &'static str {
    if recipe.expect.as_ref().is_some_and(|s| !stdout.contains(s)) {
        return "failed";
    }
    if let Some(spec) = &recipe.lean {
        if stdout.contains("sorryAx") || stdout.contains("uses \x60sorry\x60") {
            return "unknown";
        }
        let exact = format!("'{}' does not depend on any axioms", spec.theorem);
        let prefix = format!("'{}' depends on axioms: [", spec.theorem);
        if let Some(line) = stdout.lines().next_back() {
            if line == exact {
                return "passed";
            }
            if let Some(list) = line.strip_prefix(&prefix).and_then(|s| s.strip_suffix(']'))
                && list
                    .split(',')
                    .all(|x| spec.allow_axioms.iter().any(|a| a == x.trim()))
            {
                return "passed";
            }
        }
        return "unknown";
    }
    "passed"
}

fn cleanup(host: &str, name: &str) {
    let _ = docker(host)
        .args(["rm", "-f", "-v", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
fn execute(host: &str, g: &Grant, dir: &Path, run: &str) -> Result<(String, Vec<u8>)> {
    let r = &g.recipe;
    let command = if let Some(spec) = &r.lean {
        let mut source = fs::read_to_string(dir.join(&spec.file))?;
        source.push_str(&format!("\n#print axioms {}\n", spec.theorem));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(dir.join("ZhifuCheck.lean"))?;
        file.write_all(source.as_bytes())?;
        vec!["lean".to_owned(), "ZhifuCheck.lean".into()]
    } else {
        r.command.clone()
    };
    let mount = dir.to_str().context("invalid path")?;
    ensure!(!mount.contains([',', '"']), "unsupported staging directory");
    let name = format!("zhifu-{run}");
    let mut cmd = docker(host);
    cmd.args([
        "create",
        "--name",
        &name,
        "--pull=never",
        "--network=none",
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--user=65534:65534",
        "--pids-limit=128",
        "--log-driver=none",
        "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=64m",
        "--workdir=/input",
    ])
    .arg(format!("--memory={}m", r.memory_mib))
    .arg(format!("--memory-swap={}m", r.memory_mib))
    .arg(format!("--cpus={}", r.cpus))
    .arg("--mount")
    .arg(format!("type=bind,src={mount},dst=/input,readonly"))
    .args(["--entrypoint", &command[0], &g.image_id])
    .args(&command[1..]);
    let create = cmd.output()?;
    ensure!(create.status.success(), "container creation failed");
    let result = (|| -> Result<(String, Vec<u8>)> {
        let mut child = docker(host)
            .args(["start", "-a", &name])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        fn stream(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
            thread::spawn(move || {
                let mut data = Vec::new();
                let mut buf = [0u8; 8192];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let left = 512 * 1024 - data.len();
                    data.extend_from_slice(&buf[..n.min(left)]);
                }
                data
            })
        }
        let out = stream(child.stdout.take().unwrap());
        let err = stream(child.stderr.take().unwrap());
        let start = Instant::now();
        let timeout = Duration::from_secs(r.seconds.unwrap_or(r.minutes * 60).into());
        let mut expired = false;
        while child.try_wait()?.is_none() {
            if start.elapsed() > timeout {
                expired = true;
                cleanup(host, &name);
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let mut log = out.join().unwrap_or_default();
        let verdict = if expired {
            "timeout"
        } else if !child.wait()?.success() {
            "failed"
        } else if log.len() >= 512 * 1024 {
            "unknown"
        } else {
            verdict(r, &String::from_utf8_lossy(&log))
        };
        log.extend(err.join().unwrap_or_default());
        Ok((verdict.into(), log))
    })();
    cleanup(host, &name);
    result
}
fn run_recipe(v: Vault, name: String) -> Result<Value> {
    let g = grant(&v, &name)?;
    let guard = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(grants(&v).join(format!("{name}.lock")))?;
    guard.try_lock().context("recipe already running")?;
    let bytes = fs::read(&g.file)?;
    ensure!(
        sha(&bytes) == g.digest
            && serde_json::to_value(serde_json::from_slice::<Recipe>(&bytes)?)? == json!(g.recipe),
        "recipe changed; renewed approval required"
    );
    let root = v.root.clone();
    let pending = grants(&v).join(format!("{name}.pending"));
    let staging = root.join("local/verification/staging");
    fs::create_dir_all(&staging)?;
    let temp = tempfile::tempdir_in(&staging)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755))?;
    }
    ensure!(
        inputs(g.file.parent().unwrap(), &g.recipe, Some(temp.path()))? == g.inputs,
        "input changed; renewed approval required"
    );
    let run = uuid::Uuid::new_v4().to_string();
    drop(v);
    let (status, log) = if let Ok(host) = local_docker()
        && let Ok(id) = image(&host, &g.recipe.image)
    {
        ensure!(g.image_id == id, "image changed; renewed approval required");
        if let Ok(previous) = fs::read_to_string(&pending)
            && zhifu_core::valid_id(&previous)
        {
            cleanup(&host, &format!("zhifu-{previous}"));
        }
        atomic(&pending, &run)?;
        let out = execute(&host, &g, temp.path(), &run)
            .unwrap_or_else(|_| ("unavailable".to_owned(), vec![]));
        fs::remove_file(&pending)?;
        out
    } else {
        ("unavailable".to_owned(), vec![])
    };
    let v = Vault::open(root)?;
    let hash = sha(&log);
    let base = v.root.join("local/verification/runs").join(&run);
    atomic(&base.join("output.log"), log)?;
    atomic(&base.join("grant.json"), serde_json::to_vec(&g)?)?;
    let record = Record {
        schema: 1,
        kind: "verification".into(),
        title: format!("复验 · {name}"),
        project: g.recipe.project,
        summary: format!("配方 {name} 复验结果 {status}。完整输出仅在本机保存。"),
        run: run.clone(),
        origin: sha(&run),
        fingerprint: hash.clone(),
        status: status.clone(),
        observed: now(),
        params: BTreeMap::from([
            ("recipe".into(), name.clone()),
            ("recipe_hash".into(), g.digest),
            ("image_id".into(), g.image_id),
        ]),
        ..Default::default()
    };
    let result = research::save(&v, record)?;
    Ok(json!({"id":result["id"],"run":run,"status":status,"output_sha256":hash}))
}
pub fn run(v: Vault, cmd: ReproduceCmd) -> Result<Value> {
    match cmd {
        ReproduceCmd::Approve { name, file } => approve(&v, name, file),
        ReproduceCmd::Run { name } => run_recipe(v, name),
        ReproduceCmd::Revoke { name } => {
            ensure!(valid_name(&name), "invalid recipe name");
            fs::remove_file(grants(&v).join(format!("{name}.json")))?;
            Ok(json!({"revoked":name}))
        }
        ReproduceCmd::List => list(&v),
    }
}
