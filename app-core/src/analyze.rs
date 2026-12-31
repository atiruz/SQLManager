//! Planes de ejecución (EXPLAIN) e informes de diagnóstico del servidor.
use crate::i18n::{fill, tr};
use super::{db, sql};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct PlanLine {
    pub depth: usize,
    pub text: String,
    pub warnings: Vec<String>,
}

/// Con `execute`, la sentencia se ejecuta de verdad dentro de una transacción
/// que se revierte, en una conexión aparte.
struct Cancellable<'a>(&'a db::Running);

impl<'a> Cancellable<'a> {
    fn new(slot: &'a db::Running, token: tokio_postgres::CancelToken) -> Self {
        if let Ok(mut current) = slot.lock() {
            *current = Some(token);
        }
        Self(slot)
    }
}

impl Drop for Cancellable<'_> {
    fn drop(&mut self) {
        if let Ok(mut current) = self.0.lock() {
            *current = None;
        }
    }
}

pub async fn explain(session: &db::Session, statement: &str, execute: bool) -> Result<Vec<PlanLine>> {
    let parts = sql::statements(statement);
    let [one] = parts.as_slice() else {
        bail!(tr("Seleccione exactamente una sentencia para analizar"));
    };
    let options = if execute { "ANALYZE, BUFFERS, FORMAT JSON" } else { "FORMAT JSON" };
    let client = session.extra_connection().await?;
    // Para que «Cancelar» alcance esta conexión mientras dura.
    let _running = Cancellable::new(&session.analysis, client.cancel_token());
    db::run(&client, "BEGIN", 0).await?;
    // El protocolo extendido impide colar una segunda sentencia (p. ej. COMMIT).
    let prepared = client.prepare(&format!("EXPLAIN ({options}) {one}")).await.map_err(db::describe)?;
    let result = client.simple_query(&format!("EXPLAIN ({options}) {one}")).await;
    drop(prepared);
    db::run(&client, "ROLLBACK", 0).await?;
    let json: String = result
        .map_err(db::describe)?
        .into_iter()
        .find_map(|m| match m {
            tokio_postgres::SimpleQueryMessage::Row(r) => r.get(0).map(str::to_string),
            _ => None,
        })
        .ok_or_else(|| anyhow!(tr("El servidor no devolvió un plan")))?;
    parse_plan(&json)
}

pub fn parse_plan(json: &str) -> Result<Vec<PlanLine>> {
    let v: Value = serde_json::from_str(json)?;
    let root = &v[0];
    let mut out = Vec::new();
    walk(&root["Plan"], 0, &mut out);
    for key in ["Planning Time", "Execution Time"] {
        if let Some(ms) = root[key].as_f64() {
            out.push(PlanLine { depth: 0, text: format!("{key}: {ms:.3} ms"), warnings: vec![] });
        }
    }
    Ok(out)
}

fn walk(node: &Value, depth: usize, out: &mut Vec<PlanLine>) {
    let s = |k: &str| node[k].as_str();
    let n = |k: &str| node[k].as_f64();
    let mut text = s("Node Type").unwrap_or("?").to_string();
    if let Some(r) = s("Relation Name") {
        text += &fill(tr(" en {}"), &[&r]);
    }
    if let Some(i) = s("Index Name") {
        text += &fill(tr(" usando {}"), &[&i]);
    }
    let planned = n("Plan Rows").unwrap_or(0.0);
    text += &fill(tr("  (coste {}, filas est. {}"), &[&format!("{:.2}", n("Total Cost").unwrap_or(0.0)), &format!("{:.0}", planned)]);
    let actual = n("Actual Rows");
    if let (Some(rows), Some(ms)) = (actual, n("Actual Total Time")) {
        text += &fill(tr(" | reales {}, {} ms, {} vueltas"), &[&format!("{:.0}", rows), &format!("{:.3}", ms), &format!("{:.0}", n("Actual Loops").unwrap_or(1.0))]);
    }
    text += ")";
    let mut warnings = Vec::new();
    if let Some(rows) = actual {
        let ratio = (rows.max(1.0) / planned.max(1.0)).max(planned.max(1.0) / rows.max(1.0));
        if ratio >= 10.0 && (rows > 100.0 || planned > 100.0) {
            warnings.push(fill(tr("Estimación desviada x{}: pruebe ANALYZE sobre la tabla"), &[&format!("{:.0}", ratio)]));
        }
    }
    let removed = n("Rows Removed by Filter").unwrap_or(0.0);
    if s("Node Type") == Some("Seq Scan") && removed > 1000.0 && removed > actual.unwrap_or(0.0) * 10.0 {
        warnings.push(fill(tr("Lectura secuencial que descarta {} filas: valore un índice"), &[&format!("{:.0}", removed)]));
    }
    if s("Sort Space Type") == Some("Disk") {
        warnings.push(tr("La ordenación usa disco: revise work_mem o añada un índice").into());
    }
    out.push(PlanLine { depth, text, warnings });
    for child in node["Plans"].as_array().into_iter().flatten() {
        walk(child, depth + 1, out);
    }
}

/// Informes listos para ejecutar (válidos de PostgreSQL 10 en adelante).
pub const REPORTS: &[(&str, &str)] = &[
    ("Actividad actual", "SELECT pid, usename, datname, state, wait_event_type, wait_event,\n       now() - query_start AS duracion, query\nFROM pg_stat_activity\nWHERE pid <> pg_backend_pid() AND state IS NOT NULL\nORDER BY query_start;"),
    ("Bloqueos", "SELECT a.pid, pg_blocking_pids(a.pid) AS bloqueado_por, a.usename, a.query\nFROM pg_stat_activity a\nWHERE cardinality(pg_blocking_pids(a.pid)) > 0;"),
    ("Tamaño de tablas", "SELECT schemaname, relname,\n       pg_size_pretty(pg_total_relation_size(relid)) AS total,\n       pg_size_pretty(pg_relation_size(relid)) AS datos,\n       n_live_tup, n_dead_tup, last_autovacuum, last_autoanalyze\nFROM pg_stat_user_tables\nORDER BY pg_total_relation_size(relid) DESC\nLIMIT 100;"),
    ("Índices sin uso", "SELECT s.schemaname, s.relname, s.indexrelname,\n       pg_size_pretty(pg_relation_size(s.indexrelid)) AS tamano\nFROM pg_stat_user_indexes s\nJOIN pg_index i ON i.indexrelid = s.indexrelid\nWHERE s.idx_scan = 0 AND NOT i.indisunique\nORDER BY pg_relation_size(s.indexrelid) DESC;"),
    ("Acierto de caché", "SELECT datname, blks_hit, blks_read,\n       round(100.0 * blks_hit / NULLIF(blks_hit + blks_read, 0), 2) AS porcentaje\nFROM pg_stat_database WHERE datname IS NOT NULL ORDER BY datname;"),
    ("Roles", "SELECT rolname, rolsuper, rolcreatedb, rolcreaterole, rolcanlogin, rolvaliduntil\nFROM pg_roles ORDER BY rolname;"),
    ("Extensiones", "SELECT name, default_version, installed_version, comment\nFROM pg_available_extensions ORDER BY installed_version IS NULL, name;"),
    ("Configuración modificada", "SELECT name, setting, unit, source FROM pg_settings\nWHERE source NOT IN ('default', 'override') ORDER BY name;"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn warns_on_bad_estimate_and_seq_scan() {
        let json = r#"[{"Plan":{"Node Type":"Seq Scan","Relation Name":"t","Total Cost":1,"Plan Rows":5000,
            "Actual Rows":1,"Actual Total Time":2,"Rows Removed by Filter":9999},"Execution Time":2.5}]"#;
        let p = super::parse_plan(json).unwrap();
        assert_eq!(p[0].warnings.len(), 2);
        assert!(p[1].text.starts_with("Execution Time"));
    }
}
