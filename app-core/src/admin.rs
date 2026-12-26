//! SQL de administración: tablas, roles y permisos.
use super::{db::{self, Session}, sql};
use anyhow::Result;

pub const PRIVILEGES: [&str; 7] = ["SELECT", "INSERT", "UPDATE", "DELETE", "TRUNCATE", "REFERENCES", "TRIGGER"];

/// Sentencias de partida de «Nuevo objeto»: (nombre, SQL).
pub const TEMPLATES: [(&str, &str); 6] = [
    ("Tabla", "CREATE TABLE public.nueva_tabla (\n    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,\n    nombre TEXT NOT NULL\n);\n"),
    ("Vista", "CREATE VIEW public.nueva_vista AS\nSELECT 1 AS columna;\n"),
    ("Índice", "CREATE INDEX nuevo_indice ON public.tabla (columna);\n"),
    ("Secuencia", "CREATE SEQUENCE public.nueva_secuencia START 1;\n"),
    ("Función", "CREATE FUNCTION public.nueva_funcion(a integer)\nRETURNS integer\nLANGUAGE sql\nAS $$ SELECT a $$;\n"),
    ("Esquema", "CREATE SCHEMA nuevo_esquema;\n"),
];

#[derive(Debug, Default, Clone, PartialEq, uniffi::Record)]
pub struct ColumnSpec {
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    /// Expresión SQL; vacía es sin valor por defecto.
    pub default: String,
    /// Solo se usa al crear la tabla.
    pub primary_key: bool,
}

/// Columna del formulario: `original` es `None` si es nueva.
#[derive(Debug, Default, Clone, uniffi::Record)]
pub struct ColumnEdit {
    pub original: Option<ColumnSpec>,
    pub spec: ColumnSpec,
    pub removed: bool,
}

fn definition(c: &ColumnSpec) -> String {
    let mut s = format!("{} {}", sql::ident(c.name.trim()), c.data_type.trim());
    if c.not_null {
        s += " NOT NULL";
    }
    if !c.default.trim().is_empty() {
        s += &format!(" DEFAULT {}", c.default.trim());
    }
    s
}

pub fn create_table(schema: &str, table: &str, columns: &[ColumnEdit]) -> Vec<String> {
    let kept: Vec<&ColumnSpec> = columns.iter().filter(|c| !c.removed).map(|c| &c.spec).collect();
    let mut lines: Vec<String> = kept.iter().map(|c| definition(c)).collect();
    let key: Vec<String> = kept.iter().filter(|c| c.primary_key).map(|c| sql::ident(c.name.trim())).collect();
    if !key.is_empty() {
        lines.push(format!("PRIMARY KEY ({})", key.join(", ")));
    }
    vec![format!("CREATE TABLE {} (\n    {}\n)", sql::qualified(schema, table), lines.join(",\n    "))]
}

pub fn alter_table(schema: &str, table: &str, new_name: &str, columns: &[ColumnEdit]) -> Vec<String> {
    let alter = format!("ALTER TABLE {}", sql::qualified(schema, table));
    let mut out = Vec::new();
    for c in columns.iter().filter(|c| c.removed) {
        if let Some(old) = &c.original {
            out.push(format!("{alter} DROP COLUMN {}", sql::ident(&old.name)));
        }
    }
    for c in columns.iter().filter(|c| !c.removed) {
        let new = &c.spec;
        let Some(old) = &c.original else {
            out.push(format!("{alter} ADD COLUMN {}", definition(new)));
            continue;
        };
        let name = sql::ident(new.name.trim());
        if new.name.trim() != old.name {
            out.push(format!("{alter} RENAME COLUMN {} TO {name}", sql::ident(&old.name)));
        }
        if new.data_type.trim() != old.data_type {
            let kind = new.data_type.trim();
            out.push(format!("{alter} ALTER COLUMN {name} TYPE {kind} USING {name}::{kind}"));
        }
        if new.default.trim() != old.default {
            out.push(match new.default.trim() {
                "" => format!("{alter} ALTER COLUMN {name} DROP DEFAULT"),
                d => format!("{alter} ALTER COLUMN {name} SET DEFAULT {d}"),
            });
        }
        if new.not_null != old.not_null {
            let action = if new.not_null { "SET" } else { "DROP" };
            out.push(format!("{alter} ALTER COLUMN {name} {action} NOT NULL"));
        }
    }
    // Al final: las sentencias anteriores usan el nombre actual.
    if new_name.trim() != table {
        out.push(format!("{alter} RENAME TO {}", sql::ident(new_name.trim())));
    }
    out
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Role {
    pub name: String,
    pub login: bool,
    pub superuser: bool,
    pub create_db: bool,
    pub create_role: bool,
    pub connection_limit: i32,
    pub valid_until: String,
    pub member_of: Vec<String>,
    /// Usa los permisos de sus grupos sin tener que adoptarlos.
    pub inherit: bool,
    pub oid: u32,
}

impl Default for Role {
    fn default() -> Self {
        Self {
            name: String::new(),
            login: true,
            superuser: false,
            create_db: false,
            create_role: false,
            connection_limit: -1,
            valid_until: String::new(),
            member_of: Vec::new(),
            inherit: true,
            oid: 0,
        }
    }
}

/// Quién puede conectarse a una base del servidor.
#[derive(Debug, Default, Clone, PartialEq, uniffi::Record)]
pub struct Database {
    pub name: String,
    /// Cualquiera puede conectarse (permiso a PUBLIC).
    pub public: bool,
    /// Roles con `CONNECT` concedido directamente.
    pub granted: Vec<String>,
}

/// Concede o retira `CONNECT` según lo marcado para el rol.
pub fn database_access(databases: &[Database], role: &str, old_name: &str, wanted: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for d in databases {
        let had = d.granted.iter().any(|r| r == old_name);
        let has = wanted.iter().any(|w| w == &d.name);
        let (name, who) = (sql::ident(&d.name), sql::ident(role));
        if has && !had {
            out.push(format!("GRANT CONNECT ON DATABASE {name} TO {who}"));
        } else if had && !has {
            out.push(format!("REVOKE CONNECT ON DATABASE {name} FROM {who}"));
        }
    }
    out
}

/// Crea o modifica un rol; solo incluye lo que cambia respecto a `old`.
pub fn save_role(old: Option<&Role>, new: &Role, password: &str) -> Vec<String> {
    let name = sql::ident(new.name.trim());
    let base = old.cloned().unwrap_or_default();
    let mut options = Vec::new();
    let flags = [
        (new.login, base.login, "LOGIN"),
        (new.superuser, base.superuser, "SUPERUSER"),
        (new.create_db, base.create_db, "CREATEDB"),
        (new.create_role, base.create_role, "CREATEROLE"),
        (new.inherit, base.inherit, "INHERIT"),
    ];
    for (now, before, word) in flags {
        if old.is_none() || now != before {
            options.push(if now { word.to_string() } else { format!("NO{word}") });
        }
    }
    if new.connection_limit != base.connection_limit {
        options.push(format!("CONNECTION LIMIT {}", new.connection_limit));
    }
    if new.valid_until.trim() != base.valid_until {
        let until = if new.valid_until.trim().is_empty() { "infinity" } else { new.valid_until.trim() };
        options.push(format!("VALID UNTIL {}", sql::literal(until)));
    }
    if !password.is_empty() {
        options.push(format!("PASSWORD {}", sql::literal(password)));
    }
    let mut out = Vec::new();
    match old {
        None => out.push(format!("CREATE ROLE {name} WITH {}", options.join(" "))),
        Some(old) => {
            let previous = sql::ident(&old.name);
            if old.name != new.name.trim() {
                out.push(format!("ALTER ROLE {previous} RENAME TO {name}"));
            }
            if !options.is_empty() {
                out.push(format!("ALTER ROLE {name} WITH {}", options.join(" ")));
            }
        }
    }
    for group in new.member_of.iter().filter(|g| !base.member_of.contains(g)) {
        out.push(format!("GRANT {} TO {name}", sql::ident(group)));
    }
    for group in base.member_of.iter().filter(|g| !new.member_of.contains(g)) {
        out.push(format!("REVOKE {} FROM {name}", sql::ident(group)));
    }
    out
}

/// GRANT y REVOKE necesarios para pasar de `before` a `after`.
pub fn grants(schema: &str, table: &str, role: &str, before: &[String], after: &[String]) -> Vec<String> {
    let target = sql::qualified(schema, table);
    let who = if role == "PUBLIC" { role.to_string() } else { sql::ident(role) };
    let diff = |a: &[String], b: &[String]| -> Vec<String> { a.iter().filter(|p| !b.contains(p)).cloned().collect() };
    let mut out = Vec::new();
    let add = diff(after, before);
    if !add.is_empty() {
        out.push(format!("GRANT {} ON TABLE {target} TO {who}", add.join(", ")));
    }
    let remove = diff(before, after);
    if !remove.is_empty() {
        out.push(format!("REVOKE {} ON TABLE {target} FROM {who}", remove.join(", ")));
    }
    out
}

const ROLES: &str = "SELECT r.rolname, r.rolcanlogin, r.rolsuper, r.rolcreatedb, r.rolcreaterole, r.rolconnlimit,
       COALESCE(NULLIF(r.rolvaliduntil::text, 'infinity'), ''), g.rolname, r.oid, r.rolinherit
  FROM pg_catalog.pg_roles r
  LEFT JOIN pg_catalog.pg_auth_members m ON m.member = r.oid
  LEFT JOIN pg_catalog.pg_roles g ON g.oid = m.roleid
 WHERE r.rolname !~ '^pg_' ORDER BY 1, 8";

pub async fn roles(session: &Session) -> Result<Vec<Role>> {
    let mut out: Vec<Role> = Vec::new();
    for row in db::run(&session.meta, ROLES, usize::MAX).await?.pop().map(|s| s.rows).unwrap_or_default() {
        let text = |i: usize| row[i].clone().unwrap_or_default();
        if out.last().is_none_or(|r| r.name != text(0)) {
            out.push(Role {
                name: text(0),
                login: text(1) == "t",
                superuser: text(2) == "t",
                create_db: text(3) == "t",
                create_role: text(4) == "t",
                connection_limit: text(5).parse().unwrap_or(-1),
                valid_until: text(6),
                member_of: Vec::new(),
                oid: text(8).parse().unwrap_or(0),
                inherit: text(9) == "t",
            });
        }
        if let (Some(group), Some(role)) = (row[7].clone(), out.last_mut()) {
            role.member_of.push(group);
        }
    }
    Ok(out)
}

const DATABASES: &str = "SELECT d.datname,
       d.datacl IS NULL OR EXISTS (SELECT 1 FROM pg_catalog.aclexplode(d.datacl) x
                                    WHERE x.grantee = 0 AND x.privilege_type = 'CONNECT'),
       r.rolname
  FROM pg_catalog.pg_database d
  LEFT JOIN LATERAL pg_catalog.aclexplode(d.datacl) a ON a.privilege_type = 'CONNECT'
  LEFT JOIN pg_catalog.pg_roles r ON r.oid = a.grantee
 WHERE d.datallowconn AND NOT d.datistemplate ORDER BY 1";

pub async fn databases(session: &Session) -> Result<Vec<Database>> {
    let mut out: Vec<Database> = Vec::new();
    for row in db::run(&session.meta, DATABASES, usize::MAX).await?.pop().map(|s| s.rows).unwrap_or_default() {
        let name = row[0].clone().unwrap_or_default();
        if out.last().is_none_or(|d| d.name != name) {
            out.push(Database { name, public: row[1].as_deref() == Some("t"), granted: Vec::new() });
        }
        if let (Some(role), Some(d)) = (row[2].clone(), out.last_mut()) {
            d.granted.push(role);
        }
    }
    Ok(out)
}

/// Un permiso concedido directamente sobre una tabla.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Grant {
    pub role: String,
    pub privilege: String,
}

pub async fn table_grants(session: &Session, oid: u32) -> Result<Vec<Grant>> {
    let query = format!(
        "SELECT COALESCE(r.rolname, 'PUBLIC'), a.privilege_type
           FROM (SELECT (pg_catalog.aclexplode(relacl)).* FROM pg_catalog.pg_class WHERE oid = {oid}) a
           LEFT JOIN pg_catalog.pg_roles r ON r.oid = a.grantee"
    );
    let rows = db::run(&session.meta, &query, usize::MAX).await?.pop().map(|s| s.rows).unwrap_or_default();
    Ok(rows
        .into_iter()
        .map(|r| Grant { role: r[0].clone().unwrap_or_default(), privilege: r[1].clone().unwrap_or_default() })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_access_and_inherit() {
        let db = |name: &str, granted: &[&str]| Database { name: name.into(), public: false, granted: granted.iter().map(|s| s.to_string()).collect() };
        let list = [db("a", &["ana"]), db("b", &[]), db("c", &["ana"])];
        assert_eq!(
            database_access(&list, "ana", "ana", &["b".into(), "c".into()]),
            [r#"REVOKE CONNECT ON DATABASE a FROM ana"#, r#"GRANT CONNECT ON DATABASE b TO ana"#]
        );
        let role = Role { name: "ana".into(), ..Default::default() };
        let without = Role { inherit: false, ..role.clone() };
        assert_eq!(save_role(Some(&role), &without, ""), [r#"ALTER ROLE ana WITH NOINHERIT"#]);
    }

    #[test]
    fn only_changes_are_generated() {
        let spec = |n: &str| ColumnSpec { name: n.into(), data_type: "text".into(), ..Default::default() };
        let keep = ColumnEdit { original: Some(spec("a")), spec: spec("a"), removed: false };
        assert!(alter_table("s", "t", "t", std::slice::from_ref(&keep)).is_empty());
        let mut renamed = keep.clone();
        (renamed.spec.name, renamed.spec.not_null) = ("b".into(), true);
        let new = ColumnEdit { spec: spec("c"), ..Default::default() };
        let gone = ColumnEdit { removed: true, ..keep };
        let sql = alter_table("s", "t", "u", &[renamed, new, gone]);
        assert_eq!(sql.len(), 5, "{sql:?}");
        assert!(sql[0].contains("DROP COLUMN") && sql[4].ends_with("RENAME TO u"));

        let role = Role { name: "ana".into(), ..Default::default() };
        assert!(save_role(Some(&role), &role, "").is_empty());
        assert!(save_role(None, &role, "x'y")[0].contains("PASSWORD 'x''y'"));
        let grant = grants("s", "t", "PUBLIC", &["SELECT".into()], &["INSERT".into()]);
        assert!(grant[0].ends_with("TO PUBLIC") && grant[1].starts_with("REVOKE SELECT"));
    }
}
