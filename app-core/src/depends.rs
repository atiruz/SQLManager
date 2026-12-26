//! Qué objetos dependen de uno y de cuáles depende, según `pg_depend`.
use super::{
    catalog::{Object, ObjectKind},
    db::describe,
};
use anyhow::Result;
use tokio_postgres::Client;

#[derive(Debug, Clone)]
pub struct Dependency {
    pub object: Object,
    /// Restricciones, disparadores o columnas por los que existe la relación.
    pub via: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Dependencies {
    pub used_by: Vec<Dependency>,
    pub uses: Vec<Dependency>,
}

const QUERY: &str = "
WITH me(cls, obj) AS (
    SELECT $2::text::regclass::oid, $1::oid
    UNION ALL SELECT 'pg_catalog.pg_attrdef'::regclass::oid, oid FROM pg_catalog.pg_attrdef
               WHERE adrelid = $1 AND $2::text = 'pg_catalog.pg_class'
    UNION ALL SELECT 'pg_catalog.pg_rewrite'::regclass::oid, oid FROM pg_catalog.pg_rewrite
               WHERE ev_class = $1 AND $2::text = 'pg_catalog.pg_class'
    UNION ALL SELECT 'pg_catalog.pg_constraint'::regclass::oid, oid FROM pg_catalog.pg_constraint
               WHERE CASE $2::text WHEN 'pg_catalog.pg_class' THEN conrelid = $1
                                   WHEN 'pg_catalog.pg_type' THEN contypid = $1 ELSE false END
    UNION ALL SELECT 'pg_catalog.pg_trigger'::regclass::oid, oid FROM pg_catalog.pg_trigger
               WHERE tgrelid = $1 AND NOT tgisinternal AND $2::text = 'pg_catalog.pg_class'
), edges(dependent, cls, obj, deptype) AS (
    SELECT true, classid, objid, deptype FROM pg_catalog.pg_depend
     WHERE refclassid = $2::text::regclass AND refobjid = $1 AND deptype IN ('n','a')
    UNION
    SELECT false, d.refclassid, d.refobjid, d.deptype FROM pg_catalog.pg_depend d
      JOIN me ON d.classid = me.cls AND d.objid = me.obj WHERE d.deptype IN ('n','a')
), targets AS (
    SELECT e.dependent, e.deptype, x.cls, x.obj, x.via FROM edges e CROSS JOIN LATERAL (
        SELECT e.cls, e.obj, NULL::text AS via
         WHERE e.cls IN ('pg_catalog.pg_class'::regclass, 'pg_catalog.pg_proc'::regclass, 'pg_catalog.pg_type'::regclass)
        UNION ALL SELECT 'pg_catalog.pg_class'::regclass, ev_class, NULL FROM pg_catalog.pg_rewrite
         WHERE e.cls = 'pg_catalog.pg_rewrite'::regclass AND oid = e.obj
        UNION ALL SELECT 'pg_catalog.pg_class'::regclass, adrelid, 'columna ' || a.attname
          FROM pg_catalog.pg_attrdef d JOIN pg_catalog.pg_attribute a ON a.attrelid = d.adrelid AND a.attnum = d.adnum
         WHERE e.cls = 'pg_catalog.pg_attrdef'::regclass AND d.oid = e.obj
        UNION ALL SELECT CASE WHEN conrelid <> 0 THEN 'pg_catalog.pg_class'::regclass ELSE 'pg_catalog.pg_type'::regclass END,
                         CASE WHEN conrelid <> 0 THEN conrelid ELSE contypid END, conname::text
          FROM pg_catalog.pg_constraint WHERE e.cls = 'pg_catalog.pg_constraint'::regclass AND oid = e.obj
        UNION ALL SELECT 'pg_catalog.pg_class'::regclass, tgrelid, tgname::text FROM pg_catalog.pg_trigger
         WHERE e.cls = 'pg_catalog.pg_trigger'::regclass AND oid = e.obj
    ) x
), named(cls, obj, nsp, name, code) AS (
    SELECT 'pg_catalog.pg_class'::regclass, oid, relnamespace, relname::text, relkind::text
      FROM pg_catalog.pg_class WHERE relkind IN ('r','p','v','m','f','S')
    UNION ALL
    SELECT 'pg_catalog.pg_proc'::regclass, oid, pronamespace,
           proname || '(' || pg_catalog.pg_get_function_identity_arguments(oid) || ')', 'F'
      FROM pg_catalog.pg_proc
    UNION ALL
    SELECT 'pg_catalog.pg_type'::regclass, t.oid, t.typnamespace, t.typname::text, 'T' FROM pg_catalog.pg_type t
     WHERE t.typtype IN ('e','d','r') OR t.typtype = 'c' AND EXISTS
           (SELECT 1 FROM pg_catalog.pg_class r WHERE r.oid = t.typrelid AND r.relkind = 'c')
)
SELECT t.dependent, n.nspname::text, o.name, o.code, o.obj,
       COALESCE(array_agg(DISTINCT t.via) FILTER (WHERE t.via IS NOT NULL), '{}')
  FROM targets t
  JOIN named o ON o.cls = t.cls AND o.obj = t.obj
  JOIN pg_catalog.pg_namespace n ON n.oid = o.nsp
 WHERE o.obj <> $1 AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'
   -- La secuencia propia de una columna no «depende» de su tabla a estos efectos.
   AND NOT (t.dependent AND o.code = 'S' AND t.deptype = 'a')
 GROUP BY 1, 2, 3, 4, 5
 ORDER BY 1, 2, 4, 3";

pub async fn load(c: &Client, object: &Object) -> Result<Dependencies> {
    let catalog = match object.kind {
        ObjectKind::Function => "pg_catalog.pg_proc",
        ObjectKind::Type => "pg_catalog.pg_type",
        ObjectKind::Trigger => "pg_catalog.pg_trigger",
        _ => "pg_catalog.pg_class",
    };
    let mut out = Dependencies::default();
    for r in c.query(QUERY, &[&object.oid, &catalog]).await.map_err(describe)? {
        let kind = ObjectKind::from_code(&r.get::<_, String>(3));
        let dependency = Dependency { object: Object { schema: r.get(1), name: r.get(2), kind, oid: r.get(4), flavor: Default::default() }, via: r.get(5) };
        if r.get(0) {
            out.used_by.push(dependency);
        } else {
            out.uses.push(dependency);
        }
    }
    Ok(out)
}
