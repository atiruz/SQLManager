//! Lógica sin interfaz gráfica: conexión, catálogo, historial y SQL.
uniffi::setup_scaffolding!();

pub mod engine;
pub mod highlight;
pub mod i18n;
pub mod update;
pub mod xml;
mod xsd;

/// Revisión: la fecha de compilación en formato AAMMDD (ver `build.rs`).
pub const REVISION: &str = env!("SQLMANAGER_REV");
pub mod analyze;
pub mod catalog;
pub mod db;
pub mod sql;
pub mod symbols;
pub mod store;
pub mod transfer;
pub mod tunnel;
pub mod excel;
pub mod view;
pub mod admin;
pub mod depends;
pub mod diagram;
pub mod edit;
pub mod routine;
pub mod sequence;
pub mod result;
pub mod compare;
pub mod complete;
pub mod config;
pub mod migrate;
pub mod reports;
pub mod favorites;
pub mod find;
pub mod format;
mod plpgsql;
pub mod params;
pub mod secrets;
pub mod templates;
