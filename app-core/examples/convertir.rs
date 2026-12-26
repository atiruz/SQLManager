//! Convierte una configuración (`.reg` de la aplicación anterior) al formato
//! de PgManagerRT: `cargo run --example convertir -- origen destino.json`
use app_core::config::Config;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else { anyhow::bail!("uso: convertir origen destino.json") };
    let config = Config::read(&std::fs::read(from)?)?;
    std::fs::write(to, config.to_json()?)?;
    let templates = config.templates.as_ref().map_or(0, |t| t.list.len());
    println!("{} conexiones, {} consultas y {templates} plantillas", config.connections.len(), config.queries.len());
    config.notes.iter().for_each(|n| println!("{n}"));
    Ok(())
}
