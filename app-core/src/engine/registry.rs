//! Registros en bloque: bases de cada servidor, cambios comunes y contraseñas.
use super::{lock, Engine, EngineError};
use crate::i18n::{fill, tr};
use crate::store::{self, Profile};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerGroup {
    pub heading: String,
    pub ids: Vec<i64>,
}

/// Una fila del administrador: un registro, o una base aún sin registrar.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RegistryRow {
    pub id: Option<i64>,
    pub database: String,
    pub checked: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RegistryResult {
    pub added: u32,
    pub removed: u32,
}

/// Las conexiones de un usuario en un servidor, que comparten contraseña.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PasswordGroup {
    pub label: String,
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupPassword {
    pub ids: Vec<i64>,
    pub password: String,
}

fn heading(list: &[Profile]) -> String {
    let Some(first) = list.first() else { return String::new() };
    let mut address = store::address(&first.host, first.port);
    if first.ssh_enabled {
        let kind = if first.http_tunnel { tr("el proxy") } else { "SSH" };
        address = fill(tr("{} por {} {}"), &[&address, &kind, &first.ssh_host]);
    }
    match list.iter().find(|p| !p.host_alias.trim().is_empty()) {
        Some(p) => format!("{} ({address})", p.host_alias.trim()),
        None => address,
    }
}

#[uniffi::export]
impl Engine {
    pub fn server_groups(&self) -> Result<Vec<ServerGroup>> {
        let groups = store::by_server(&self.profiles()?);
        Ok(groups.into_iter().map(|(_, l)| ServerGroup { heading: heading(&l), ids: l.iter().map(|p| p.id).collect() }).collect())
    }

    /// Registra las marcadas y quita las desmarcadas. Las
    /// altas copian el acceso y las contraseñas guardadas de `template`.
    pub fn apply_registrations(&self, template: i64, rows: Vec<RegistryRow>) -> Result<RegistryResult> {
        let source = self.profile(template)?;
        let mut done = RegistryResult { added: 0, removed: 0 };
        // Primero las altas: así el servidor no desaparece a medias.
        for row in rows.iter().filter(|r| r.id.is_none() && r.checked) {
            let new = Profile { id: 0, database: row.database.clone(), autoconnect: false, ..source.clone() };
            self.save_profile_from(new, String::new(), String::new(), template)?;
            done.added += 1;
        }
        for row in rows.iter().filter(|r| !r.checked) {
            let Some(id) = row.id else { continue };
            self.delete_profile(id)?;
            done.removed += 1;
        }
        Ok(done)
    }

    /// Lo que difiera entre `before` y `after` se aplica a todas las conexiones
    /// indicadas. Las contraseñas vacías no cambian las guardadas.
    pub fn save_server(
        &self,
        ids: Vec<i64>,
        before: Profile,
        after: Profile,
        password: String,
        ssh_secret: String,
    ) -> Result<()> {
        let old: Vec<Profile> = self.profiles()?.into_iter().filter(|p| ids.contains(&p.id)).collect();
        for mut profile in old {
            store::apply_server_changes(&mut profile, &before, &after);
            lock(&self.store).save_profile(&profile)?;
            if !password.is_empty() {
                store::save_password(profile.id, &password)?;
            }
            if !ssh_secret.is_empty() {
                store::save_ssh_secret(profile.id, &ssh_secret)?;
            }
        }
        Ok(())
    }

    /// Con `only`, solo los grupos que incluyen esas conexiones.
    pub fn password_groups(&self, only: Option<Vec<i64>>) -> Result<Vec<PasswordGroup>> {
        let mut out = Vec::new();
        for (_, list) in store::by_server(&self.profiles()?) {
            let users: BTreeSet<&str> = list.iter().map(|p| p.user.as_str()).collect();
            for user in users {
                let ids: Vec<i64> = list
                    .iter()
                    .filter(|p| p.user == user && only.as_ref().is_none_or(|o| o.contains(&p.id)))
                    .map(|p| p.id)
                    .collect();
                if !ids.is_empty() {
                    out.push(PasswordGroup { label: format!("{user} @ {}", heading(&list)), ids });
                }
            }
        }
        Ok(out)
    }

    /// Guarda en el llavero las que no estén vacías; devuelve cuántas conexiones.
    pub fn save_group_passwords(&self, groups: Vec<GroupPassword>) -> Result<u32> {
        let chosen: Vec<(i64, String)> = groups
            .into_iter()
            .filter(|g| !g.password.is_empty())
            .flat_map(|g| g.ids.into_iter().map(move |id| (id, g.password.clone())))
            .collect();
        store::save_passwords(&chosen)?;
        Ok(chosen.len() as u32)
    }
}
