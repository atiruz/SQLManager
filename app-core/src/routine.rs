//! Compilación de funciones y procedimientos: se prueban en una transacción que
//! se revierte, y solo se guardan cuando se confirma.
use crate::i18n::{tr};
use super::{
    catalog,
    db::{self, Session},
    sql::{self, Kind},
};
use anyhow::{anyhow, bail, Result};
use tokio_postgres::{error::ErrorPosition, Client};

/// La función que se está modificando, tal como se leyó.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub oid: u32,
    pub definition: String,
}

#[derive(Debug, Default)]
pub struct Compiled {
    /// Cambió el nombre o los argumentos: se crea otra y la original se queda.
    pub another: bool,
    pub notices: Vec<String>,
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    /// Línea del texto, empezando en 1, si el servidor la indica.
    pub line: Option<usize>,
}

impl From<anyhow::Error> for Failure {
    fn from(e: anyhow::Error) -> Self {
        Self { message: format!("{e:#}"), line: None }
    }
}

/// Solo se compila una definición de función o procedimiento.
fn check(text: &str) -> Result<()> {
    let words: Vec<String> = sql::tokens(text)
        .into_iter()
        .filter(|t| !matches!(t.0, Kind::Space | Kind::Comment))
        .take(4)
        .map(|t| t.1.to_lowercase())
        .collect();
    let rest = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["create", "or", "replace", what, ..] => Some(what.to_string()),
        ["create", what, ..] => Some(what.to_string()),
        _ => None,
    };
    if !matches!(rest.as_deref(), Some("function" | "procedure")) {
        bail!("El texto debe ser un CREATE [OR REPLACE] FUNCTION o PROCEDURE");
    }
    Ok(())
}

async fn count(c: &Client) -> Result<i64> {
    let row = c.query_one("SELECT count(*) FROM pg_catalog.pg_proc", &[]).await.map_err(db::describe)?;
    Ok(row.get(0))
}

/// La definición actual, escrita igual que en la ficha del objeto.
async fn definition(c: &Client, oid: u32) -> Result<Option<String>> {
    c.batch_execute("SET LOCAL search_path = pg_catalog").await.map_err(db::describe)?;
    let q = "SELECT pg_catalog.pg_get_functiondef(oid) FROM pg_catalog.pg_proc WHERE oid = $1";
    let row = c.query_opt(q, &[&oid]).await.map_err(db::describe)?;
    c.batch_execute("SET LOCAL search_path TO DEFAULT").await.map_err(db::describe)?;
    Ok(row.map(|r| catalog::routine_ddl(r.get(0))))
}

async fn run(c: &Client, text: &str, loaded: &Loaded) -> Result<bool, Failure> {
    // No quedarse esperando a quien tenga bloqueada la función.
    c.batch_execute("SET LOCAL lock_timeout = '10s'").await.map_err(db::describe)?;
    if definition(c, loaded.oid).await?.as_ref() != Some(&loaded.definition) {
        return Err(anyhow!(tr("La función cambió en el servidor desde que se abrió. Copie su texto y pulse Actualizar.")).into());
    }
    let before = count(c).await?;
    // El protocolo extendido admite una sola sentencia: no se puede colar un COMMIT.
    if let Err(e) = c.execute(text, &[]).await {
        let line = e.as_db_error().and_then(|d| match d.position() {
            Some(ErrorPosition::Original(p)) => {
                Some(1 + text.chars().take(*p as usize).filter(|&c| c == '\n').count())
            }
            _ => None,
        });
        return Err(Failure { message: format!("{:#}", db::describe(e)), line });
    }
    Ok(count(c).await? > before)
}

/// Con `commit` en falso solo comprueba: al terminar no queda nada cambiado.
pub async fn compile(session: Session, text: &str, loaded: &Loaded, commit: bool) -> Result<Compiled, Failure> {
    check(text)?;
    // Conexión propia, para no tocar transacciones abiertas en las pestañas.
    let session = session.with_own_editor().await?;
    let client = session.editor.clone();
    client.batch_execute("BEGIN").await.map_err(db::describe)?;
    session.take_notices();
    let result = run(&client, text, loaded).await;
    let notices = session.take_notices();
    let end = if commit && result.is_ok() { "COMMIT" } else { "ROLLBACK" };
    let ended = client.batch_execute(end).await.map_err(db::describe);
    let another = result?;
    ended?;
    Ok(Compiled { another, notices })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_routine_definitions() {
        assert!(check("-- x\nCREATE OR REPLACE FUNCTION f() ...").is_ok());
        assert!(check("create procedure p()").is_ok());
        assert!(check("drop function f()").is_err());
        assert!(check("commit").is_err());
    }
}
