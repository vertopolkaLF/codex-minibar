//! Heals usage rows that were scanned while their model had no catalog rate.
//!
//! Scanners freeze `estimated_cost_microusd` at scan time. When the LiteLLM
//! catalog later learns a model, rows with `requests > 0 AND priced_requests = 0`
//! are repriced here from their stored token columns. Already priced rows are
//! never touched, and models that still have no rate stay unpriced, so the
//! pass is idempotent.
//!
//! * Codex: `codex_events` (account-attributed events, the source of truth for
//!   the primary instance) plus the per-file cache tables `usage_file_model_daily`
//!   / `usage_file_daily` and the rollups `usage_daily` / `usage_model_daily`.
//!   Stored `input_tokens` already includes cached tokens. Codex logs record no
//!   cache writes, so none are priced; the scanner prices the same request
//!   identically. `codex_legacy_*` tables are frozen historical totals and are left
//!   alone, as are `usage_hourly` (not populated for Codex) and mixed
//!   priced/unpriced aggregate rows (the unpriced share is unknown).
//! * Claude: `usage_events` stores `input + cache_creation` merged and clips the
//!   cache-read count, so the exact cost cannot be rebuilt from columns. Matching
//!   events are re-read from the still-existing JSONL logs with the scanner's
//!   own line parser; events whose log was deleted stay unpriced rather than
//!   getting a wrong cost. The provider rollup is then rebuilt exactly as a
//!   scan builds it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
};

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

use super::ProviderStore;
use crate::{
    providers::instances::ProviderId,
    providers::registry::ProviderKind,
    usage,
    usage::pricing::{self, RequestTokens},
};

/// `(provider, model, tokens)` to `(cost, cache savings)`; `None` while the
/// model has no rate.
pub(crate) type Pricer<'a> = dyn Fn(ProviderKind, &str, RequestTokens) -> Option<(u64, u64)> + 'a;

/// Reprices every unpriced row whose model the current catalog can price, once
/// per catalog generation. `seen` is the caller's last healed generation; each
/// usage worker keeps its own so it heals before its own scan loads the cache.
/// Returns whether anything changed.
// Only the non-test worker loop reprices.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn reprice_for_current_catalog(seen: &mut u64) -> Result<bool> {
    let generation = pricing::catalog_generation();
    if generation == 0 || generation == *seen {
        return Ok(false);
    }
    let changed = super::with_store(|store| store.reprice_unpriced_usage(&pricing::price))?;
    *seen = generation;
    Ok(changed)
}

type ClaudeKey = (DateTime<Utc>, Option<String>, Option<String>, u64);

/// Enough tokens to tell whether the catalog has a rate for a model.
const PROBE: RequestTokens = RequestTokens {
    input: 1,
    cache_read: 0,
    cache_creation: 0,
    output: 0,
};

fn codex_tokens(input: u64, cached: u64, output: u64) -> RequestTokens {
    RequestTokens {
        input,
        cache_read: cached,
        cache_creation: 0,
        output,
    }
}

impl ProviderStore {
    /// One transaction per provider family.
    pub(crate) fn reprice_unpriced_usage(&self, pricer: &Pricer<'_>) -> Result<bool> {
        let codex = self.reprice_codex(pricer)?;
        let claude = self.reprice_claude(pricer)?;
        Ok(codex || claude)
    }

    fn reprice_codex(&self, pricer: &Pricer<'_>) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = false;
        let mut priceable: HashMap<String, bool> = HashMap::new();
        let mut can_price = |model: &str| -> bool {
            *priceable
                .entry(model.to_owned())
                .or_insert_with(|| pricer(ProviderKind::Codex, model, PROBE).is_some())
        };

        // Account-attributed events.
        let events: Vec<(i64, i64, i64, String, u64, u64, u64)> = {
            let mut q = tx.prepare(
                "SELECT e.session, e.ts, e.sig, n.name, e.input_tokens, e.cached_input_tokens, e.output_tokens
                 FROM codex_events e JOIN codex_names n ON n.id = e.model
                 WHERE e.requests > 0 AND e.priced_requests = 0",
            )?;
            let mut rows = q.query([])?;
            let mut events = Vec::new();
            while let Some(r) = rows.next()? {
                let model: String = r.get(3)?;
                if can_price(&model) {
                    events.push((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        model,
                        r.get::<_, i64>(4)? as u64,
                        r.get::<_, i64>(5)? as u64,
                        r.get::<_, i64>(6)? as u64,
                    ));
                }
            }
            events
        };
        {
            let mut update = tx.prepare(
                "UPDATE codex_events SET estimated_cost_microusd=?4, priced_requests=requests, cache_savings_microusd=?5
                 WHERE session=?1 AND ts=?2 AND sig=?3 AND priced_requests=0",
            )?;
            for (session, ts, sig, model, input, cached, output) in events {
                if let Some((cost, savings)) = pricer(
                    ProviderKind::Codex,
                    &model,
                    codex_tokens(input, cached, output),
                ) {
                    changed |=
                        update.execute(params![session, ts, sig, cost as i64, savings as i64])? > 0;
                }
            }
        }

        // Per-file model/day cache rows (also the data of non-primary instances).
        let rows: Vec<(String, String, String, String, u64, u64, u64)> = {
            let mut q = tx.prepare(
                "SELECT provider, path, date, model, input_tokens, cached_input_tokens, output_tokens
                 FROM usage_file_model_daily WHERE requests > 0 AND priced_requests = 0",
            )?;
            q.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, i64>(5)? as u64,
                    r.get::<_, i64>(6)? as u64,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut file_days = BTreeSet::new();
        let mut model_days = BTreeMap::<_, BTreeSet<_>>::new();
        {
            let mut update = tx.prepare(
                "UPDATE usage_file_model_daily SET estimated_cost_microusd=?5, priced_requests=requests, cache_savings_microusd=?6
                 WHERE provider=?1 AND path=?2 AND date=?3 AND model=?4 AND priced_requests=0",
            )?;
            for (provider, path, date, model, input, cached, output) in rows {
                if ProviderId::lookup(&provider).is_none_or(|id| id.kind() != ProviderKind::Codex)
                    || !can_price(&model)
                {
                    continue;
                }
                let Some((cost, savings)) = pricer(
                    ProviderKind::Codex,
                    &model,
                    codex_tokens(input, cached, output),
                ) else {
                    continue;
                };
                if update.execute(params![
                    provider,
                    path,
                    date,
                    model,
                    cost as i64,
                    savings as i64
                ])? > 0
                {
                    changed = true;
                    file_days.insert((provider.clone(), path, date.clone()));
                    model_days
                        .entry(provider)
                        .or_default()
                        .insert((date, model));
                }
            }
        }
        // File keys match the primary key prefix. Reuse one indexed lookup per file/day.
        if !file_days.is_empty() {
            let mut file = tx.prepare(
                "UPDATE usage_file_daily AS parent
                 SET (estimated_cost_microusd, priced_requests, cache_savings_microusd) =
                     (totals.cost, totals.priced, totals.savings)
                 FROM (SELECT SUM(requests) AS requests, SUM(estimated_cost_microusd) AS cost,
                              SUM(priced_requests) AS priced, SUM(cache_savings_microusd) AS savings
                       FROM usage_file_model_daily
                       WHERE provider=?1 AND path=?2 AND date=?3) AS totals
                 WHERE parent.provider=?1 AND parent.path=?2 AND parent.date=?3
                   AND parent.requests=totals.requests",
            )?;
            for (provider, path, date) in file_days {
                file.execute(params![provider, path, date])?;
            }

            // Path precedes date in both child keys. Scan each affected provider once
            // per table, filtering BEFORE SUM so unrelated groups cannot overflow.
            // Bind the changed pairs as one JSON array regardless of history size.
            let mut daily = tx.prepare(
                "UPDATE usage_daily AS parent
                 SET (estimated_cost_microusd, priced_requests, cache_savings_microusd) =
                     (totals.cost, totals.priced, totals.savings)
                 FROM (SELECT date, SUM(requests) AS requests, SUM(estimated_cost_microusd) AS cost,
                              SUM(priced_requests) AS priced, SUM(cache_savings_microusd) AS savings
                       FROM usage_file_daily
                       WHERE provider=?1 AND date IN (SELECT json_extract(value,'$[0]') FROM json_each(?2))
                       GROUP BY date) AS totals
                 WHERE parent.provider=?1 AND parent.date=totals.date
                   AND parent.requests=totals.requests",
            )?;
            let mut models = tx.prepare(
                "UPDATE usage_model_daily AS parent
                 SET (estimated_cost_microusd, priced_requests, cache_savings_microusd) =
                     (totals.cost, totals.priced, totals.savings)
                 FROM (SELECT date, model, SUM(requests) AS requests, SUM(estimated_cost_microusd) AS cost,
                              SUM(priced_requests) AS priced, SUM(cache_savings_microusd) AS savings
                       FROM usage_file_model_daily
                       WHERE provider=?1 AND (date,model) IN (
                           SELECT json_extract(value,'$[0]'), json_extract(value,'$[1]') FROM json_each(?2))
                       GROUP BY date, model) AS totals
                 WHERE parent.provider=?1 AND parent.date=totals.date AND parent.model=totals.model
                   AND parent.requests=totals.requests",
            )?;
            for (provider, pairs) in model_days {
                let keys = serde_json::to_string(&pairs)?;
                daily.execute(params![provider, keys])?;
                models.execute(params![provider, keys])?;
            }
        }

        tx.commit()?;
        Ok(changed)
    }

    fn reprice_claude(&self, pricer: &Pricer<'_>) -> Result<bool> {
        struct Row {
            provider: String,
            path: String,
            ord: i64,
            key: ClaudeKey,
            input: u64,
            model: String,
        }
        let mut by_path: HashMap<String, Vec<Row>> = HashMap::new();
        let mut priceable: HashMap<String, bool> = HashMap::new();
        {
            let mut q = self.conn.prepare(
                "SELECT provider, path, event_ord, ts, message_id, request_id, input_tokens, output_tokens, model
                 FROM usage_events WHERE requests > 0 AND priced_requests = 0 AND model IS NOT NULL",
            )?;
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                // Once a valid Claude event has established a missing rate, skip
                // decoding timestamps and copying log identifiers for that model.
                let model: String = row.get(8)?;
                if priceable.get(&model) == Some(&false) {
                    continue;
                }
                let provider: String = row.get(0)?;
                let ts: String = row.get(3)?;
                let Ok(ts) = DateTime::parse_from_rfc3339(&ts) else {
                    continue;
                };
                if ProviderId::lookup(&provider).is_none_or(|id| id.kind() != ProviderKind::Claude)
                {
                    continue;
                }
                // Only models the catalog can price are worth re-reading logs for.
                let ok = *priceable
                    .entry(model.clone())
                    .or_insert_with(|| pricer(ProviderKind::Claude, &model, PROBE).is_some());
                if ok {
                    let path: String = row.get(1)?;
                    by_path.entry(path.clone()).or_default().push(Row {
                        provider,
                        path,
                        ord: row.get(2)?,
                        key: (
                            ts.with_timezone(&Utc),
                            row.get(4)?,
                            row.get(5)?,
                            row.get::<_, i64>(7)? as u64,
                        ),
                        input: row.get::<_, i64>(6)? as u64,
                        model,
                    });
                }
            }
        }
        if by_path.is_empty() {
            return Ok(false);
        }

        let tx = self.conn.unchecked_transaction()?;
        let mut touched = BTreeSet::new();
        {
            let mut update = tx.prepare(
                "UPDATE usage_events SET estimated_cost_microusd=?4, priced_requests=requests, cache_savings_microusd=?5
                 WHERE provider=?1 AND path=?2 AND event_ord=?3 AND priced_requests=0",
            )?;
            for (path, rows) in by_path {
                let Ok(raw) = fs::read(&path) else { continue };
                let mut lines: HashMap<ClaudeKey, Vec<RequestTokens>> = HashMap::new();
                for line in raw.split(|&b| b == b'\n') {
                    if !line.windows(7).any(|w| w == b"\"usage\"") {
                        continue;
                    }
                    // Lines with a reported cost were priced at scan time.
                    if let Some(line) = usage::parse_claude_line(line)
                        .filter(|line| line.reported_cost_microusd.is_none())
                    {
                        let key = (
                            line.timestamp,
                            line.message_id,
                            line.request_id,
                            line.tokens.output,
                        );
                        lines.entry(key).or_default().push(line.tokens);
                    }
                }
                for row in rows {
                    // The stored input folds in cache creation and cache read
                    // (older rows omit the cache read).
                    let Some(&tokens) = lines.get(&row.key).and_then(|candidates| {
                        candidates.iter().find(|tokens| {
                            tokens.input == row.input
                                || tokens.input.saturating_sub(tokens.cache_read) == row.input
                        })
                    }) else {
                        continue;
                    };
                    let Some((cost, savings)) = pricer(ProviderKind::Claude, &row.model, tokens)
                    else {
                        continue;
                    };
                    if update.execute(params![
                        row.provider,
                        row.path,
                        row.ord,
                        cost as i64,
                        savings as i64
                    ])? > 0
                    {
                        touched.insert(row.provider);
                    }
                }
            }
        }
        for provider in &touched {
            let id = ProviderId::lookup(provider)
                .unwrap_or_else(|| ProviderId::new(ProviderKind::Claude, provider));
            let cache = self.load_claude_cache(id)?;
            self.write_rollup(id, &usage::claude_rollup(&cache), None)?;
        }
        tx.commit()?;
        Ok(!touched.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use serde_json::json;
    use std::fs;

    fn store() -> ProviderStore {
        let store = ProviderStore::from_conn(Connection::open_in_memory().unwrap());
        store.migrate().unwrap();
        store
    }

    fn pricer() -> impl Fn(ProviderKind, &str, RequestTokens) -> Option<(u64, u64)> {
        pricing::test_pricer(&json!({
            "gpt-6-luna": {"input_cost_per_token": 0.000001, "output_cost_per_token": 0.000004, "cache_read_input_token_cost": 0.0000001},
            "claude-x": {"input_cost_per_token": 0.000003, "output_cost_per_token": 0.000015, "cache_read_input_token_cost": 0.0000003, "cache_creation_input_token_cost": 0.00000375}
        }))
    }

    // cargo test --locked bench_codex_repricing -- --ignored --nocapture
    #[test]
    #[ignore = "disk benchmark"]
    fn bench_codex_repricing() -> Result<()> {
        let rate = json!({"input_cost_per_token":0.000001,"output_cost_per_token":0.000004});
        let price = pricing::test_pricer(&json!({"gpt-a":rate,"gpt-b":rate,"gpt-c":rate}));
        for count in [10000, 1, 0] {
            for _ in 0..3 {
                let dir = tempfile::tempdir()?;
                let s = super::super::tests::test_store(&dir.path().join("usage.db"));
                s.conn.execute_batch("BEGIN;")?;
                s.conn.execute(
                    "WITH RECURSIVE seq(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM seq WHERE i<9999)
                     INSERT INTO usage_file_model_daily
                     SELECT 'codex',printf('f%05d',i),date('2026-01-01','+'||(i%180)||' days'),
                            'gpt-'||char(97+i/180%3),1000,0,100,1,1400*(i>=?1),i>=?1,0 FROM seq",
                    [count],
                )?;
                s.conn.execute_batch(
                    "INSERT INTO usage_file_daily(provider,path,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd)
                     SELECT provider,path,date,1000,0,100,1,estimated_cost_microusd,priced_requests,0 FROM usage_file_model_daily;
                     INSERT INTO usage_daily(provider,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd)
                     SELECT provider,date,sum(input_tokens),0,sum(output_tokens),count(*),sum(estimated_cost_microusd),sum(priced_requests),0 FROM usage_file_daily GROUP BY provider,date;
                     INSERT INTO usage_model_daily
                     SELECT provider,date,model,sum(input_tokens),0,sum(output_tokens),count(*),sum(estimated_cost_microusd),sum(priced_requests),0 FROM usage_file_model_daily GROUP BY provider,date,model;
                     COMMIT; PRAGMA wal_checkpoint(TRUNCATE);",
                )?;
                let start = std::time::Instant::now();
                let changed = s.reprice_codex(&price)?;
                eprintln!("{count} changed: {:?}", start.elapsed());
                assert_eq!(changed, count != 0);
                for table in ["usage_daily", "usage_model_daily"] {
                    let totals: (i64, i64) = s.conn.query_row(
                        &format!(
                            "SELECT sum(priced_requests),sum(estimated_cost_microusd) FROM {table}"
                        ),
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    assert_eq!(totals, (10000, 14000000));
                }
            }
        }
        Ok(())
    }
    #[test]
    fn codex_rollups_respect_coverage_and_provider_boundaries() -> Result<()> {
        let s = store();
        s.conn.execute_batch(
            "INSERT INTO usage_file_model_daily VALUES
             ('codex','a','d','gpt-6-luna',1000,400,100,1,0,0,0),
             ('codex','a','d','old',1,0,0,2,17,1,3),
             ('codex','b','d','gpt-6-luna',1,0,0,1,9,1,2),
             ('codex','c','d','unknown',1,0,0,1,0,0,0),
             ('codex','a','other','gpt-6-luna',1,0,0,1,9,1,2),
             ('codex-two','a','d','gpt-6-luna',100,0,0,1,0,0,0),
             ('claude','a','d','gpt-6-luna',100,0,0,1,0,0,0);
             INSERT INTO usage_file_daily(provider,path,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd) VALUES
             ('codex','a','d',0,0,0,3,17,1,3),
             ('codex','b','d',0,0,0,1,9,1,2),
             ('codex','c','d',0,0,0,1,0,0,0),
             ('codex-two','a','d',0,0,0,2,55,1,4);
             INSERT INTO usage_daily(provider,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd) VALUES
             ('codex','d',0,0,0,5,0,0,0),
             ('codex-two','d',0,0,0,3,77,1,6);
             INSERT INTO usage_model_daily VALUES
             ('codex','d','gpt-6-luna',0,0,0,2,9,1,2),
             ('codex','d','old',0,0,0,2,88,1,5),
             ('codex','other','gpt-6-luna',0,0,0,1,99,1,7),
             ('codex-two','d','gpt-6-luna',0,0,0,2,66,1,8);",
        )?;
        let totals = |source: &str| -> rusqlite::Result<(i64, i64, i64)> {
            s.conn.query_row(&format!("SELECT estimated_cost_microusd,priced_requests,cache_savings_microusd FROM {source}"), [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
        };
        let p = pricer();
        assert!(s.reprice_codex(&p)?);
        assert_eq!(
            totals("usage_daily WHERE provider='codex'")?,
            (1066, 3, 365)
        );
        assert_eq!(
            totals("usage_model_daily WHERE provider='codex' AND date='d' AND model='gpt-6-luna'")?,
            (1049, 2, 362)
        );
        assert_eq!(totals("usage_model_daily WHERE model='old'")?, (88, 1, 5));
        assert_eq!(totals("usage_model_daily WHERE date='other'")?, (99, 1, 7));
        assert_eq!(
            totals("usage_file_model_daily WHERE provider='claude'")?,
            (0, 0, 0)
        );
        assert_eq!(
            totals("usage_file_model_daily WHERE provider='codex-two'")?,
            (100, 1, 0)
        );
        assert_eq!(
            totals("usage_file_daily WHERE provider='codex-two'")?,
            (55, 1, 4)
        );
        assert_eq!(
            totals("usage_daily WHERE provider='codex-two'")?,
            (77, 1, 6)
        );
        assert_eq!(
            totals("usage_model_daily WHERE provider='codex-two'")?,
            (66, 1, 8)
        );
        assert!(!s.reprice_codex(&p)?);
        Ok(())
    }

    #[test]
    fn codex_unpriced_rows_are_priced_and_rollups_follow() {
        let s = store();
        s.conn
            .execute_batch(
                "INSERT INTO codex_names(id,name) VALUES(1,'gpt-6-luna'),(2,'mystery');
             INSERT INTO codex_events(session,ts,sig,account,date,model,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd)
             VALUES(1,1,1,1,'2026-09-22',1,1000,400,100,1,0,0,0),
                   (1,2,2,1,'2026-09-22',2,1000,0,100,1,0,0,0),
                   (1,3,3,1,'2026-09-22',1,1000,0,100,1,777,1,0);
             INSERT INTO usage_file_model_daily VALUES('codex','f','2026-09-22','gpt-6-luna',1000,400,100,1,0,0,0);
             INSERT INTO usage_file_daily(provider,path,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd)
               VALUES('codex','f','2026-09-22',1000,400,100,1,0,0,0);
             INSERT INTO usage_daily(provider,date,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd)
               VALUES('codex','2026-09-22',1000,400,100,1,0,0,0);
             INSERT INTO usage_model_daily VALUES('codex','2026-09-22','gpt-6-luna',1000,400,100,1,0,0,0);",
            )
            .unwrap();
        // A missing rate only rules out a model for this catalog pass.
        assert!(!s.reprice_unpriced_usage(&|_, _, _| None).unwrap());
        let p = pricer();
        s.conn
            .execute_batch(
                "CREATE TRIGGER fail_rollup BEFORE UPDATE ON usage_model_daily
             BEGIN SELECT RAISE(ABORT,'rollup failed'); END;",
            )
            .unwrap();
        assert!(
            s.reprice_codex(&p)
                .unwrap_err()
                .to_string()
                .contains("rollup failed")
        );
        for table in [
            "codex_events WHERE ts=1",
            "usage_file_model_daily",
            "usage_file_daily",
            "usage_daily",
            "usage_model_daily",
        ] {
            let priced: i64 = s
                .conn
                .query_row(&format!("SELECT priced_requests FROM {table}"), [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(priced, 0, "{table}");
        }
        s.conn.execute_batch("DROP TRIGGER fail_rollup").unwrap();
        assert!(s.reprice_unpriced_usage(&p).unwrap());
        let ev = |ts: i64| -> (i64, i64) {
            s.conn
                .query_row(
                    "SELECT estimated_cost_microusd, priced_requests FROM codex_events WHERE ts=?1",
                    [ts],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap()
        };
        // 600*1e-6 + 400*1e-7 + 100*4e-6 = 0.00104 USD
        assert_eq!(ev(1), (1040, 1));
        assert_eq!(ev(2), (0, 0));
        assert_eq!(ev(3), (777, 1));
        for table in ["usage_file_daily", "usage_daily", "usage_model_daily"] {
            let v: (i64, i64) = s
                .conn
                .query_row(
                    &format!("SELECT estimated_cost_microusd, priced_requests FROM {table}"),
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!(v, (1040, 1), "{table}");
        }
        assert!(!s.reprice_unpriced_usage(&p).unwrap());
    }

    #[test]
    fn claude_unpriced_event_is_repriced_from_its_log_and_rollups_update() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a.jsonl");
        let line = r#"{"type":"assistant","timestamp":"2026-09-22T10:00:00+00:00","requestId":"r1","message":{"id":"m1","model":"claude-x","usage":{"input_tokens":100,"output_tokens":50,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200}}}"#;
        fs::write(&log, format!("{line}\n")).unwrap();
        let path = log.to_string_lossy().into_owned();
        let s = store();
        let insert = "INSERT INTO usage_events(provider,path,event_ord,ts,message_id,request_id,is_sidechain,has_speed,input_tokens,cached_input_tokens,output_tokens,requests,estimated_cost_microusd,priced_requests,cache_savings_microusd,model)";
        s.conn
            .execute(
                &format!("{insert} VALUES('claude',?1,0,'2026-09-22T10:00:00+00:00','m1','r1',0,0,300,100,50,1,0,0,0,'claude-x')"),
                [&path],
            )
            .unwrap();
        s.conn
            .execute(
                &format!("{insert} VALUES('claude',?1,1,'2026-09-22T11:00:00+00:00','m2','r2',0,0,10,0,5,1,0,0,0,'<synthetic>')"),
                [&path],
            )
            .unwrap();
        // A missing rate only rules out a model for this catalog pass.
        assert!(!s.reprice_unpriced_usage(&|_, _, _| None).unwrap());
        let p = pricer();
        assert!(s.reprice_unpriced_usage(&p).unwrap());
        // 100*3e-6 + 1000*3e-7 + 200*3.75e-6 + 50*1.5e-5 = 0.0021 USD
        let (cost, priced): (i64, i64) = s
            .conn
            .query_row(
                "SELECT estimated_cost_microusd, priced_requests FROM usage_events WHERE event_ord=0",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((cost, priced), (2100, 1));
        let synthetic: i64 = s
            .conn
            .query_row(
                "SELECT priced_requests FROM usage_events WHERE event_ord=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(synthetic, 0);
        let daily: i64 = s
            .conn
            .query_row(
                "SELECT SUM(estimated_cost_microusd) FROM usage_daily WHERE provider='claude'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let model: i64 = s
            .conn
            .query_row(
                "SELECT SUM(estimated_cost_microusd) FROM usage_model_daily WHERE provider='claude' AND model='claude-x'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((daily, model), (2100, 2100));
    }
}
