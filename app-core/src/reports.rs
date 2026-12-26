//! Consultas de búsqueda en metadatos, tamaños, extensiones y parámetros.
use super::sql;

const USER: &str = "n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'";

/// Columnas: tipo, esquema, objeto, coincidencia, oid, código de clase.
pub fn search(text: &str, version: i32) -> String {
    // La búsqueda es literal: `%` y `_` no son comodines.
    let t = sql::literal(&text.to_lowercase());
    let has = |e: &str| format!("pg_catalog.strpos(pg_catalog.lower({e}), {t}) > 0");
    let plain = if version >= 110_000 { "p.prokind IN ('f','p')" } else { "NOT p.proisagg AND NOT p.proiswindow" };
    let relation = "FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace";
    format!(
        "SELECT 'Objeto', n.nspname, c.relname, COALESCE(pg_catalog.obj_description(c.oid, 'pg_class'), ''), c.oid, c.relkind::text
           {relation} WHERE c.relkind IN ('r','p','v','m','f','S') AND {USER} AND ({name} OR {comment})
         UNION ALL
         SELECT 'Columna', n.nspname, c.relname, a.attname || ' ' || pg_catalog.format_type(a.atttypid, a.atttypmod), c.oid, c.relkind::text
           {relation} JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
          WHERE c.relkind IN ('r','p','v','m','f') AND {USER} AND {column}
         UNION ALL
         SELECT 'En la vista', n.nspname, c.relname, '', c.oid, c.relkind::text
           {relation} WHERE c.relkind IN ('v','m') AND {USER} AND {view}
         UNION ALL
         SELECT CASE WHEN {fname} THEN 'Función' ELSE 'En la función' END, n.nspname,
                p.proname || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')', '', p.oid, 'F'
           FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
          WHERE {plain} AND {USER} AND ({fname} OR {body})
         ORDER BY 1, 2, 3 LIMIT 500",
        name = has("c.relname::text"),
        comment = has("COALESCE(pg_catalog.obj_description(c.oid, 'pg_class'), '')"),
        column = has("a.attname::text"),
        view = has("pg_catalog.pg_get_viewdef(c.oid)"),
        fname = has("p.proname::text"),
        body = has("p.prosrc"),
    )
}

/// Tamaños en MB (numéricos, para poder ordenar y sumar).
pub const SIZES: &str = "SELECT n.nspname AS esquema, c.relname AS tabla,
    round(pg_catalog.pg_total_relation_size(c.oid) / 1048576.0, 2) AS total_mb,
    round(pg_catalog.pg_relation_size(c.oid) / 1048576.0, 2) AS datos_mb,
    round(pg_catalog.pg_indexes_size(c.oid) / 1048576.0, 2) AS indices_mb,
    greatest(c.reltuples, 0)::bigint AS filas_estimadas
  FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
 WHERE c.relkind IN ('r','m') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
 ORDER BY pg_catalog.pg_total_relation_size(c.oid) DESC;
 SELECT pg_catalog.current_database() AS base,
    round(pg_catalog.pg_database_size(pg_catalog.current_database()) / 1048576.0, 2) AS total_mb";

pub const EXTENSIONS: &str = "SELECT name, COALESCE(installed_version, ''), default_version, COALESCE(comment, '')
  FROM pg_catalog.pg_available_extensions ORDER BY installed_version IS NULL, name";

pub const SETTINGS: &str = "SELECT name AS parametro, setting AS valor, COALESCE(unit, '') AS unidad,
    category AS categoria, short_desc AS descripcion, source AS origen
  FROM pg_catalog.pg_settings ORDER BY name";
