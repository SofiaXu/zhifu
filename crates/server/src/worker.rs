//! A durable PostgreSQL queue. A lease lock protects each attempt; the model has
//! no write access. We re-read the baseline inside the publication transaction.
use crate::{
    ApiError, AppState,
    accounts::audit,
    admin::Settings,
    harness::{self, Failure, Proposal},
    team::{self, Revision},
};
use sqlx::{FromRow, PgPool};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, FromRow, Debug)]
pub struct Job {
    pub id: Uuid,
    lease: Uuid,
    title: String,
    body: String,
    source: String,
    entry_id: Option<Uuid>,
    corrects: Option<Uuid>,
}

impl Job {
    fn target(&self) -> Uuid {
        self.entry_id.or(self.corrects).unwrap_or(self.id)
    }
}

pub async fn run(state: AppState) {
    let mut ticker = tokio::time::interval(Duration::from_millis(750));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut maintenance = tokio::time::interval(Duration::from_secs(300));
    loop {
        tokio::select! {
            _ = maintenance.tick()=>{
                if maintain(&state.pool).await.is_err(){eprintln!("Queue maintenance failed")}
            },
            _ = ticker.tick()=>{
                if !state.model.configured(){continue}
                match claim(&state.pool).await {
                    Err(_)=> eprintln!("Queue claim failed"),
                    Ok(None)=>{},
                    Ok(Some(job))=>{
                        let state=state.clone();
                        tokio::spawn(async move{
                            if process(&state,&job).await.is_err(){
                                eprintln!("Queue task {} interrupted, waiting for lease expiry",job.id)
                            }
                        });
                    }
                }
            }
        }
    }
}

pub async fn maintain(pool: &PgPool) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at<=now()")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM invitations WHERE expires_at<=now()")
        .execute(&mut *tx)
        .await?;
    // One periodic review per published head, even after multiple corrections.
    sqlx::query("UPDATE submissions s SET status='queued',attempts=0,ready_at=now(),updated_at=now(),error=NULL
        FROM current_entries e,settings c WHERE c.review_days>0 AND NOT c.paused AND s.status='published'
        AND s.id=e.source_ids[cardinality(e.source_ids)] AND e.updated_at < now()-c.review_days*interval '1 day'
        AND NOT EXISTS(SELECT 1 FROM submissions pending WHERE pending.entry_id=e.entry_id
        AND pending.status IN ('running','queued','retrying'))").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn claim(pool: &PgPool) -> Result<Option<Job>, ApiError> {
    let mut tx = pool.begin().await?;
    let cfg: Settings = sqlx::query_as("SELECT * FROM settings FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if cfg.paused {
        return Ok(None);
    }
    sqlx::query("UPDATE submissions SET status='failed',error='任务租约多次过期',lease=NULL,updated_at=now()
        WHERE status='running' AND ready_at<=now() AND attempts>=5").execute(&mut *tx).await?;
    let running: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM submissions WHERE status='running' AND ready_at>now()",
    )
    .fetch_one(&mut *tx)
    .await?;
    if running >= i64::from(cfg.concurrency) {
        return Ok(None);
    }
    let job=sqlx::query_as("WITH next AS (
        SELECT id FROM submissions WHERE status IN ('queued','retrying','running') AND ready_at<=now()
        ORDER BY ready_at,created_at LIMIT 1 FOR UPDATE SKIP LOCKED
    )
    UPDATE submissions s SET lease=$1,status='running',attempts=attempts+1,
        ready_at=now()+interval '180 seconds',updated_at=now(),error=NULL
        FROM next WHERE s.id=next.id
        RETURNING s.id,s.lease,s.title,s.body,s.source,s.entry_id,s.corrects")
        .bind(Uuid::new_v4()).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(job)
}

pub async fn process(s: &AppState, job: &Job) -> Result<(), ApiError> {
    let old: Option<Revision> = sqlx::query_as("SELECT * FROM current_entries WHERE entry_id=$1")
        .bind(job.target())
        .fetch_optional(&s.pool)
        .await?;
    if old.is_none() && job.corrects.is_some() {
        return fail(&s.pool, job, Failure::Rejected).await;
    }
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM submissions WHERE id=$1 AND lease=$2
        AND status='running' AND ready_at>now())",
    )
    .bind(job.id)
    .bind(job.lease)
    .fetch_one(&s.pool)
    .await?;
    if !active {
        return Ok(());
    }
    let proposal =
        match harness::organize(s, &job.title, &job.body, &job.source, old.as_ref()).await {
            Ok(p) => p,
            Err(reason) => return fail(&s.pool, job, reason).await,
        };
    publish(&s.pool, job, old, proposal).await
}

async fn publish(
    pool: &PgPool,
    job: &Job,
    old: Option<Revision>,
    p: Proposal,
) -> Result<(), ApiError> {
    let id = job.target();
    let terms = format!("{} {}", p.title, p.tags.join(" "));
    let matches = team::search(pool, &terms.chars().take(900).collect::<String>(), 6, 0).await?;
    let related: Vec<Uuid> = matches
        .iter()
        .filter_map(|row| row["id"].as_str()?.parse().ok())
        .filter(|target| *target != id)
        .take(5)
        .collect();

    let mut tx = pool.begin().await?;
    team::lock_publication(&mut tx).await?;
    let job_is_current = sqlx::query(
        "SELECT id FROM submissions WHERE id=$1 AND lease=$2
        AND status='running' AND ready_at>now() FOR UPDATE",
    )
    .bind(job.id)
    .bind(job.lease)
    .fetch_optional(&mut *tx)
    .await?
    .is_some();
    if !job_is_current {
        return Ok(());
    }
    let current: Option<i32> =
        sqlx::query_scalar("SELECT revision FROM current_entries WHERE entry_id=$1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if current != old.as_ref().map(|v| v.revision) {
        // Rebuild on the new base instead of overwriting a concurrent correction.
        sqlx::query(
            "UPDATE submissions SET status='queued',ready_at=now(),lease=NULL,
            attempts=attempts-1,updated_at=now(),error='基础版本已变化，重新整理' WHERE id=$1",
        )
        .bind(job.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    let mut sources = old.map(|v| v.source_ids).unwrap_or_default();
    if !sources.contains(&job.id) {
        sources.push(job.id)
    }
    let rev: i32 = sqlx::query_scalar(
        "INSERT INTO revisions(entry_id,revision,title,body,status,tags,source_ids,related)
        VALUES($1,(SELECT coalesce(max(revision),0)+1 FROM revisions WHERE entry_id=$1),
        $2,$3,$4,$5,$6,$7) RETURNING revision",
    )
    .bind(id)
    .bind(p.title)
    .bind(p.body)
    .bind(p.status)
    .bind(p.tags)
    .bind(sources)
    .bind(related)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE submissions SET entry_id=$2,status='published',updated_at=now(),lease=NULL,error=NULL WHERE id=$1")
        .bind(job.id).bind(id).execute(&mut *tx).await?;
    audit(&mut tx, "system", "entry.publish", format!("{id}@{rev}")).await?;
    tx.commit().await?;
    Ok(())
}

async fn fail(pool: &PgPool, job: &Job, err: Failure) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    let defer = matches!(err, Failure::Budget | Failure::Busy | Failure::Credentials);
    let status: Option<String> = sqlx::query_scalar(
        "UPDATE submissions SET
        status=CASE WHEN $5 OR (NOT $4 AND attempts>=5) THEN 'failed' ELSE 'retrying' END,
        error=$3,updated_at=now(),lease=NULL,attempts=attempts-(CASE WHEN $4 THEN 1 ELSE 0 END),
        ready_at=now()+make_interval(secs=>coalesce($6,5*power(2,least(6,attempts-1))))
        WHERE id=$1 AND lease=$2 AND status='running' RETURNING status",
    )
    .bind(job.id)
    .bind(job.lease)
    .bind(err.reason())
    .bind(defer)
    .bind(err == Failure::Rejected)
    .bind(match err {
        Failure::Budget => Some(600.0_f64),
        Failure::Busy => Some(3.0),
        Failure::Credentials => Some(60.0),
        _ => None,
    })
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(status) = status {
        if err == Failure::Credentials {
            sqlx::query("UPDATE settings SET paused=true")
                .execute(&mut *tx)
                .await?;
        }
        audit(&mut tx, "system", &format!("job.{status}"), job.id).await?;
    }
    tx.commit().await?;
    Ok(())
}
