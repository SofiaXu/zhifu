use super::*;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// Optional extensions can return additional candidates without owning note storage.
pub trait SemanticSearch {
    fn candidates(&self, query: &str, limit: usize) -> Result<Vec<String>>;
}

impl Vault {
    fn db_path(&self) -> std::path::PathBuf {
        self.root.join("index/search.sqlite")
    }
    fn index_write(&self, db: &mut Connection, docs: &[Note]) -> Result<()> {
        let tx = db.transaction()?;
        for d in docs {
            tx.execute(
                "DELETE FROM text_index WHERE rowid=(SELECT rowid FROM docs WHERE id=?1)",
                [&d.id],
            )?;
            tx.execute("DELETE FROM docs WHERE id=?1", [&d.id])?;
            tx.execute("DELETE FROM links WHERE src=?1", [&d.id])?;
            if d.deleted {
                continue;
            }
            let meta = format!(
                "{} {} {} {} {}",
                d.project,
                d.tags.join(" "),
                d.aliases.join(" "),
                d.status,
                d.attachments
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            tx.execute(
                "INSERT INTO docs(id,title,kind,project,status,updated) VALUES(?,?,?,?,?,?)",
                params![d.id, d.title, d.kind, d.project, d.status, d.updated],
            )?;
            tx.execute(
                "INSERT INTO text_index(rowid,title,meta,body) VALUES(?,?,?,?)",
                params![tx.last_insert_rowid(), d.title, meta, d.body],
            )?;
            for link in &d.links {
                tx.execute(
                    "INSERT INTO links VALUES(?,?,?)",
                    params![d.id, link.rel, link.target],
                )?;
            }
        }
        tx.execute("REPLACE INTO marker VALUES(1,?)", [self.head()?])?;
        tx.commit()?;
        Ok(())
    }
    pub fn reindex(&self) -> Result<usize> {
        let docs = self.all()?;
        fs::create_dir_all(self.root.join("index"))?;
        let t = tempfile::NamedTempFile::new_in(self.root.join("index"))?;
        let mut db = Connection::open(t.path())?;
        db.execute_batch(
            "CREATE TABLE marker(version INTEGER PRIMARY KEY,head TEXT);
   CREATE TABLE docs(id TEXT UNIQUE,title TEXT,kind TEXT,project TEXT,status TEXT,updated TEXT);
   CREATE VIRTUAL TABLE text_index USING fts5(title,meta,body,tokenize='trigram');
   CREATE TABLE links(src TEXT,rel TEXT,dst TEXT);
   CREATE INDEX bysrc ON links(src); CREATE INDEX bydst ON links(dst);",
        )?;
        self.index_write(&mut db, &docs)?;
        drop(db);
        t.persist(self.db_path())?;
        Ok(docs.len())
    }
    fn current_index(&self, expected: &str) -> Result<Connection> {
        let db = Connection::open_with_flags(
            self.db_path(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        let head: String =
            db.query_row("SELECT head FROM marker WHERE version=1", [], |r| r.get(0))?;
        ensure!(head == expected, "stale index");
        Ok(db)
    }
    pub(crate) fn update_index(&self, notes: &[Note]) -> Result<()> {
        let prev = self.git_parent()?;
        if let Ok(mut db) = self.current_index(&prev) {
            self.index_write(&mut db, notes)?;
        } else {
            self.reindex()?;
        }
        Ok(())
    }
    fn index(&self) -> Result<Connection> {
        let head = self.head()?;
        if let Ok(db) = self.current_index(&head) {
            return Ok(db);
        }
        self.reindex()?;
        self.current_index(&head)
    }
    pub fn related(&self, id: &str) -> Result<Vec<Value>> {
        let db = self.index()?;
        let mut stmt=db.prepare("SELECT l.src,l.rel,l.dst,d.title,d.status FROM links l LEFT JOIN docs d ON d.id=CASE WHEN src=?1 THEN dst ELSE src END WHERE l.src=?1 OR l.dst=?1")?;
        Ok(stmt.query_map([id],|r|Ok(json!({"from":r.get::<_,String>(0)?,"rel":r.get::<_,String>(1)?,"to":r.get::<_,String>(2)?,"title":r.get::<_,Option<String>>(3)?,"status":r.get::<_,Option<String>>(4)?})))?.collect::<rusqlite::Result<_>>()?)
    }
    pub fn search(
        &self,
        q: &str,
        project: Option<&str>,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Value>> {
        let db = self.index()?;
        let long = q.chars().count() >= 3;
        let (filter, rank) = if long {
            ("text_index MATCH ?1", "bm25(text_index,10,5,1)")
        } else {
            (
                "instr(lower(f.title||' '||f.meta||' '||f.body),lower(?1))>0",
                "CASE WHEN instr(lower(f.title),lower(?1))>0 THEN 0 ELSE 1 END",
            )
        };
        let mut stmt=db.prepare(&format!("SELECT d.id,d.title,d.kind,d.project,d.status,d.updated,f.body FROM text_index f JOIN docs d ON f.rowid=d.rowid WHERE ({filter}) AND (?2 IS NULL OR d.project=?2) AND (?3 IS NULL OR d.kind=?3) ORDER BY {rank},d.updated DESC LIMIT ?4"))?;
        let term = if long {
            format!("\"{}\"", q.replace('"', "\"\""))
        } else {
            q.to_string()
        };
        let found=stmt.query_map(params![term,project,kind,limit.min(500)],|r|{
   let body:String=r.get(6)?;
   let pos=body.find(q).map_or(0,|i|body[..i].chars().count().saturating_sub(40));
   Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"kind":r.get::<_,String>(2)?,"project":r.get::<_,String>(3)?,"status":r.get::<_,String>(4)?,"updated":r.get::<_,String>(5)?,"excerpt":body.chars().skip(pos).take(180).collect::<String>()}))
  })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }
}
