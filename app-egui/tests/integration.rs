//! Requiere un servidor desechable: PGMRT_TEST_PORT=5499 cargo test
//! (usuario `postgres`, base `postgres`, autenticación trust en localhost).
use pg_manager_rt::core::{admin, analyze, catalog, complete, db::Session, depends, diagram, edit, excel, store::Profile, symbols, transfer};

#[tokio::test(flavor = "multi_thread")]
async fn end_to_end() {
    let Ok(port) = std::env::var("PGMRT_TEST_PORT") else {
        eprintln!("omitida: defina PGMRT_TEST_PORT");
        return;
    };
    let profile = Profile { port: port.parse().unwrap(), ssl_mode: "disable".into(), ..Default::default() };
    let s = Session::open(profile, String::new(), String::new()).await.unwrap();
    // Una transacción con error no se puede dar por confirmada.
    s.run("BEGIN", 0).await.unwrap();
    assert!(s.run("SELECT 1/0", 0).await.is_err());
    assert!(s.commit().await.is_err());
    s.run("ROLLBACK", 0).await.unwrap();
    s.run("BEGIN", 0).await.unwrap();
    s.commit().await.unwrap();
    // Cancelar alcanza también a un análisis, que corre en otra conexión.
    let start = std::time::Instant::now();
    let (plan, stopped) = tokio::join!(analyze::explain(&s, "SELECT pg_sleep(30)", true), async {
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        s.cancel().await
    });
    stopped.unwrap();
    assert!(plan.is_err() && start.elapsed().as_secs() < 10);
    // Los NOTICE llegan junto con el resultado, sin esperar.
    s.take_notices();
    s.run("DO $$ BEGIN RAISE NOTICE 'hola %', 1; END $$", 0).await.unwrap();
    assert_eq!(s.take_notices(), ["NOTICE: hola 1"]);
    s.run(
        "DROP SCHEMA IF EXISTS rt CASCADE; CREATE SCHEMA rt;
         CREATE TABLE rt.cliente(id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, nombre text NOT NULL);
         CREATE TABLE rt.\"Pedido\"(id serial PRIMARY KEY, cliente int REFERENCES rt.cliente, total numeric(10,2),
             doble numeric GENERATED ALWAYS AS (total * 2) STORED);
         CREATE INDEX ON rt.\"Pedido\"(total);
         CREATE VIEW rt.v AS SELECT * FROM rt.cliente;
         CREATE FUNCTION rt.f(a int) RETURNS int LANGUAGE sql AS 'select a';",
        10,
    )
    .await
    .unwrap();

    // Túnel por un proxy HTTP que exige usuario y contraseña.
    let proxy = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let (mut client, _) = proxy.accept().await.unwrap();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(client.read_u8().await.unwrap());
                }
                let head = String::from_utf8(head).unwrap();
                // «ana:clave» en base64.
                if !head.contains("Proxy-Authorization: Basic YW5hOmNsYXZl\r\n") {
                    client.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").await.unwrap();
                    return;
                }
                let target = head.split_whitespace().nth(1).unwrap().to_string();
                let mut server = tokio::net::TcpStream::connect(target).await.unwrap();
                client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    let via = Profile {
        ssh_enabled: true,
        http_tunnel: true,
        ssh_host: "127.0.0.1".into(),
        ssh_port: proxy_port,
        ssh_user: "ana".into(),
        ..s.profile.clone()
    };
    let through = Session::open(via.clone(), String::new(), "clave".into()).await.unwrap();
    let r = through.run("SELECT 40 + 2", 1).await.unwrap();
    assert_eq!(r[0].rows[0][0].as_deref(), Some("42"));
    let refused = Session::open(via, String::new(), "otra".into()).await;
    assert!(refused.is_err_and(|e| e.to_string().contains("contraseña")));

    // Diagrama: la referenciada queda a la izquierda y la línea une las columnas.
    let d = diagram::load(&s.meta, "rt").await.unwrap();
    let find = |name: &str| d.tables.iter().find(|t| t.name == name).unwrap();
    assert_eq!(d.tables.len(), 2);
    assert!(find("cliente").x < find("Pedido").x && d.links.len() == 1);
    assert!(find("Pedido").columns.iter().any(|c| c.name == "cliente" && c.foreign && !c.primary));
    assert!(find("cliente").columns[0].primary);

    // Carga CSV (con BOM y delimitador) y atomicidad ante una fila errónea.
    let dir = std::env::temp_dir().join(format!("pgmrt-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("c.csv");
    std::fs::write(&csv, "\u{feff}nombre\nAna\n\"Luis; hijo\"\n").unwrap();
    assert_eq!(transfer::import_csv(&s, "rt", "cliente", &csv, b';').await.unwrap(), 2);
    std::fs::write(&csv, "cliente,total\n1,5\n999,1\n").unwrap();
    assert!(transfer::import_csv(&s, "rt", "Pedido", &csv, b',').await.is_err());

    let r = s.run("SELECT count(*) FROM rt.\"Pedido\"; SELECT * FROM rt.cliente", 1).await.unwrap();
    assert_eq!(r[0].rows[0][0].as_deref(), Some("0"));
    assert!(r[1].truncated() && r[1].count == 2);

    let out = dir.join("o.csv");
    transfer::export_query(&s, "SELECT nombre FROM rt.cliente ORDER BY id -- fin", &out).await.unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "nombre\nAna\nLuis; hijo\n");
    assert!(transfer::export_query(&s, "DELETE FROM rt.cliente RETURNING *", &out).await.is_err());

    // Excel: exportar una consulta, volver a cargarla y fechas/nulos.
    s.run("CREATE TABLE rt.hoja(n numeric, codigo text, dia date, nota text)", 0).await.unwrap();
    s.run("INSERT INTO rt.hoja VALUES (1.5,'007','2026-12-24',''), (NULL,'x',NULL,NULL)", 0).await.unwrap();
    let book = dir.join("h.xlsx");
    transfer::export_query(&s, "SELECT * FROM rt.hoja", &book).await.unwrap();
    s.run("TRUNCATE rt.hoja", 0).await.unwrap();
    let sheet = excel::sheet_names(&book).unwrap().remove(0);
    assert_eq!(transfer::import_sheet(&s, "rt", "hoja", &book, &sheet).await.unwrap(), 2);
    let r = s.run("SELECT n, codigo, dia FROM rt.hoja ORDER BY codigo", 9).await.unwrap();
    assert_eq!(r[0].rows[0], [Some("1.5".into()), Some("007".into()), Some("2026-12-24".into())]);
    assert_eq!(r[0].rows[1], [None, Some("x".into()), None]);

    // Sesiones independientes: cada una con su transacción y a la vez.
    let other = s.clone().with_own_editor().await.unwrap();
    s.run("BEGIN; INSERT INTO rt.hoja(codigo) VALUES ('sin confirmar')", 0).await.unwrap();
    let (slow, seen) = tokio::join!(s.run("SELECT pg_sleep(0.5)", 1), other.run("SELECT count(*) FROM rt.hoja", 1));
    slow.unwrap();
    assert_eq!(seen.unwrap()[0].rows[0][0].as_deref(), Some("2"));
    s.run("ROLLBACK", 0).await.unwrap();

    // Editor de datos: tipos con formato propio, y aviso si la fila cambió.
    s.run("CREATE TABLE rt.edit(id int PRIMARY KEY, ok boolean, c char(4), j json)", 0).await.unwrap();
    s.run("INSERT INTO rt.edit VALUES (1, true, 'a', '{\"x\":1}'), (2, NULL, NULL, NULL)", 0).await.unwrap();
    let object = |name: &str, list: &[catalog::Object]| list.iter().find(|o| o.name == name).unwrap().clone();
    let list = catalog::objects(&s.meta, "rt", s.version).await.unwrap();
    let table = catalog::details(&s.meta, object("edit", &list), s.version).await.unwrap();
    let q = edit::page_query("rt", "edit", &table.columns, "", 10, 0).unwrap();
    let rows = s.run(&q, 10).await.unwrap().remove(0).rows;
    let mut changes = edit::Changes::default();
    changes.updates.insert((0, 1), Some("false".into()));
    changes.updates.insert((0, 2), Some("b".into()));
    changes.updates.insert((0, 3), None);
    changes.updates.insert((1, 1), Some("true".into()));
    changes.inserted.push(vec![Some(Some("3".into())), None, None, None]);
    let statements = edit::statements("rt", "edit", &table.columns, &rows, &changes).unwrap();
    edit::apply(&s, &statements, true, true).await.unwrap();
    let count = s.run("SELECT * FROM rt.edit WHERE ok IS NOT DISTINCT FROM false AND c = 'b' AND j IS NULL", 9).await.unwrap();
    assert_eq!(count[0].rows.len(), 1);
    // Los valores originales ya no coinciden: no se guarda nada.
    changes.inserted[0][0] = Some(Some("4".into()));
    let stale = edit::statements("rt", "edit", &table.columns, &rows, &changes).unwrap();
    assert!(edit::apply(&s, &stale, true, true).await.is_err());
    assert_eq!(s.run("SELECT * FROM rt.edit", 9).await.unwrap()[0].count, 3);

    // Diseñador de tablas, roles y permisos contra el servidor.
    let spec = |name: &str, kind: &str| admin::ColumnSpec { name: name.into(), data_type: kind.into(), ..Default::default() };
    let id = admin::ColumnSpec { primary_key: true, ..spec("id", "bigint GENERATED BY DEFAULT AS IDENTITY") };
    let new = |spec| admin::ColumnEdit { spec, ..Default::default() };
    let create = admin::create_table("rt", "nueva", &[new(id), new(spec("monto", "integer"))]);
    edit::apply(&s, &create, true, false).await.unwrap();
    let list = catalog::objects(&s.meta, "rt", s.version).await.unwrap();
    let table = catalog::details(&s.meta, object("nueva", &list), s.version).await.unwrap();
    let mut columns: Vec<admin::ColumnEdit> = table
        .columns
        .iter()
        .map(|c| {
            let mut old = spec(&c.name, &c.data_type);
            (old.not_null, old.default) = (c.not_null, c.default.clone().unwrap_or_default());
            admin::ColumnEdit { original: Some(old.clone()), spec: old, removed: false }
        })
        .collect();
    columns[1].spec = admin::ColumnSpec { default: "0".into(), not_null: true, ..spec("importe", "numeric(10,2)") };
    edit::apply(&s, &admin::alter_table("rt", "nueva", "final", &columns), true, false).await.unwrap();

    let name = format!("rt_rol_{}", std::process::id());
    let role = admin::Role { name: name.clone(), valid_until: "2030-01-01".into(), ..Default::default() };
    edit::apply(&s, &admin::save_role(None, &role, "clave"), true, false).await.unwrap();
    let granted = admin::grants("rt", "final", &name, &[], &["SELECT".into(), "UPDATE".into()]);
    edit::apply(&s, &granted, true, false).await.unwrap();
    let revoked = admin::grants("rt", "final", &name, &["SELECT".into(), "UPDATE".into()], &[]);
    edit::apply(&s, &revoked, true, false).await.unwrap();
    edit::apply(&s, &[format!("DROP ROLE \"{name}\"")], true, false).await.unwrap();
    edit::apply(&s, &["VACUUM (ANALYZE) rt.final".into()], false, false).await.unwrap();

    // Columnas para autocompletar, tal como las da el servidor.
    let index = symbols::load(&s.meta, s.version).await.unwrap();
    let text = "select e. from rt.edit e";
    let found = complete::columns(text, 9, &index).unwrap();
    assert_eq!(found.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["c", "id", "j", "ok"]);
    assert!(found.all);
    assert_eq!(found.columns[1].mark, "[P]");

    // Ficha del objeto: claves, únicos, comentarios, índices y foráneas.
    s.run(
        "CREATE TABLE rt.ficha(id serial PRIMARY KEY, email text NOT NULL UNIQUE, a int, b int,
             jefe int REFERENCES rt.ficha(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED, UNIQUE (a, b));
         CREATE INDEX ficha_min ON rt.ficha (lower(email)) WHERE a > 0;
         COMMENT ON COLUMN rt.ficha.email IS 'correo'",
        0,
    )
    .await
    .unwrap();
    for sql in [
        "CREATE FUNCTION rt.uno() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "CREATE FUNCTION rt.varios() RETURNS SETOF int LANGUAGE sql AS 'SELECT 1'",
        "CREATE PROCEDURE rt.hacer() LANGUAGE sql AS 'SELECT 1'",
    ] {
        s.run(sql, 0).await.unwrap();
    }
    let list = catalog::objects(&s.meta, "rt", s.version).await.unwrap();
    for (name, flavor) in [("uno()", catalog::Flavor::Value), ("varios()", catalog::Flavor::Set), ("hacer()", catalog::Flavor::Procedure)] {
        assert_eq!(object(name, &list).flavor, flavor, "{name}");
    }
    let card = catalog::details(&s.meta, object("ficha", &list), s.version).await.unwrap();
    let column = |name: &str| card.columns.iter().find(|c| c.name == name).unwrap();
    assert!(column("id").primary_key && column("id").unique.is_none());
    assert_eq!((column("email").unique, column("a").unique), (Some(true), Some(false)));
    assert_eq!(column("email").comment.as_deref(), Some("correo"));
    let f = &card.foreign_keys[0];
    assert_eq!((f.on_delete.as_str(), f.on_update.as_str(), f.initially_deferred), ("CASCADE", "NO ACTION", true));
    let index = card.indexes.iter().find(|i| i.name == "ficha_min").unwrap();
    assert!(index.expression.as_deref().unwrap().contains("lower") && index.columns.is_empty());
    assert!(index.predicate.is_some() && !index.unique && index.method == "btree");
    assert_eq!(card.constraints.len(), 4);

    // Dependencias: claves de otras tablas, vistas, secuencias y tipos.
    s.run(
        "CREATE TYPE rt.nivel AS ENUM ('a');
         CREATE TABLE rt.base(id serial PRIMARY KEY, n rt.nivel);
         CREATE TABLE rt.hija(base int CONSTRAINT fk_hija_base REFERENCES rt.base);
         CREATE VIEW rt.vista_base AS SELECT id FROM rt.base",
        0,
    )
    .await
    .unwrap();
    let list = catalog::objects(&s.meta, "rt", s.version).await.unwrap();
    let card = catalog::details(&s.meta, object("base", &list), s.version).await.unwrap();
    let names = |l: &[depends::Dependency]| -> Vec<String> { l.iter().map(|d| d.object.name.clone()).collect() };
    let mut used_by = names(&card.dependencies.used_by);
    used_by.sort();
    assert_eq!(used_by, ["hija", "vista_base"]);
    assert!(card.dependencies.used_by.iter().any(|d| d.via == ["fk_hija_base"]));
    let mut uses = names(&card.dependencies.uses);
    uses.sort();
    assert_eq!(uses, ["base_id_seq", "nivel"]);
    for name in ["base_id_seq", "nivel", "vista_base"] {
        let other = catalog::details(&s.meta, object(name, &list), s.version).await.unwrap();
        let all = [names(&other.dependencies.used_by), names(&other.dependencies.uses)].concat();
        assert!(all.iter().any(|n| n == "base"), "{name}: {all:?}");
    }

    // Nombres reconocidos en el editor, y SQL de cada clase de tipo.
    s.run(
        "CREATE TYPE rt.color AS ENUM ('a','b'); CREATE DOMAIN rt.positivo AS int NOT NULL CHECK (VALUE > 0);
         CREATE TYPE rt.par AS (x int, y text); CREATE TYPE rt.rango AS RANGE (subtype = int4)",
        0,
    )
    .await
    .unwrap();
    let index = symbols::load(&s.meta, s.version).await.unwrap();
    let text = "select null::rt.color, null::rt.positivo, null::rt.par, null::rt.rango from rt.edit";
    let found = index.references(text);
    assert_eq!(found.len(), 5);
    s.meta.batch_execute("SET search_path = pg_catalog").await.unwrap();
    for (reference, expected) in found.iter().zip(["AS ENUM ('a', 'b')", "CHECK", "x INTEGER\n  ,y TEXT", "SUBTYPE = INTEGER"]) {
        let details = catalog::details(&s.meta, reference.object.clone(), s.version).await.unwrap();
        assert!(details.ddl.contains(expected), "{}", details.ddl);
    }
    s.meta.batch_execute("RESET search_path").await.unwrap();

    let databases = catalog::databases(&s.meta).await.unwrap();
    assert!(databases.contains(&"postgres".to_string()) && !databases.contains(&"template1".to_string()));

    // Catálogo, DDL y plantillas.
    let objects = catalog::objects(&s.meta, "rt", s.version).await.unwrap();
    s.meta.batch_execute("SET search_path = pg_catalog").await.unwrap();
    for o in objects {
        let d = catalog::details(&s.meta, o, s.version).await.unwrap();
        assert!(!d.ddl.is_empty());
        if d.object.kind != catalog::ObjectKind::Function {
            println!("{}\n", d.ddl);
        }
        if d.object.name == "Pedido" {
            assert_eq!(d.foreign_keys.len(), 1);
            let q = d.select(&catalog::SelectSpec { joins: vec![0], order_by: Some(0), ..Default::default() });
            s.run(&q, 10).await.unwrap();
            let insert = d.template(catalog::Template::Insert);
            assert!(insert.contains("total") && !insert.contains("doble"), "{insert}");
        }
    }

    // ANALYZE no debe dejar cambios, ni admitir una segunda sentencia.
    let plan = analyze::explain(&s, "DELETE FROM rt.cliente", true).await.unwrap();
    assert!(!plan.is_empty());
    assert!(analyze::explain(&s, "SELECT 1; COMMIT", true).await.is_err());
    let r = s.run("SELECT count(*) FROM rt.cliente", 10).await.unwrap();
    assert_eq!(r[0].rows[0][0].as_deref(), Some("2"));

    for (name, query) in analyze::REPORTS {
        s.run(query, 10).await.unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    // Cancelación.
    let other = s.clone();
    let slow = tokio::spawn(async move { other.run("SELECT pg_sleep(30)", 1).await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    s.cancel().await.unwrap();
    assert!(slow.await.unwrap().is_err());

    // Respaldo y restauración en una base nueva.
    let dump = dir.join("r.dump");
    transfer::run_tool(&s, transfer::Tool::Backup, &dump).await.unwrap();
    s.run("DROP DATABASE IF EXISTS rt_copia", 0).await.unwrap();
    s.run("CREATE DATABASE rt_copia", 0).await.unwrap();
    let copy = Session::open(Profile { database: "rt_copia".into(), ..s.profile.clone() }, String::new(), String::new()).await.unwrap();
    transfer::run_tool(&copy, transfer::Tool::Restore, &dump).await.unwrap();
    let r = copy.run("SELECT count(*) FROM rt.cliente", 10).await.unwrap();
    assert_eq!(r[0].rows[0][0].as_deref(), Some("2"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Requiere además un sshd desechable: PGMRT_TEST_SSH_PORT y PGMRT_TEST_SSH_KEY
/// (clave con frase `PGMRT_TEST_SSH_PHRASE`), más PGMRT_KNOWN_HOSTS.
#[tokio::test(flavor = "multi_thread")]
async fn through_ssh_tunnel() {
    let (Ok(port), Ok(ssh_port), Ok(key), Ok(phrase)) = (
        std::env::var("PGMRT_TEST_PORT"),
        std::env::var("PGMRT_TEST_SSH_PORT"),
        std::env::var("PGMRT_TEST_SSH_KEY"),
        std::env::var("PGMRT_TEST_SSH_PHRASE"),
    ) else {
        eprintln!("omitida: defina las variables PGMRT_TEST_SSH_*");
        return;
    };
    std::env::set_var("PGMRT_ASKPASS_PROGRAM", env!("CARGO_BIN_EXE_SQLManager"));
    let mut profile = Profile {
        host: "127.0.0.1".into(),
        port: port.parse().unwrap(),
        ssl_mode: "disable".into(),
        ssh_enabled: true,
        ssh_host: "127.0.0.1".into(),
        ssh_port: ssh_port.parse().unwrap(),
        ssh_key: key,
        ssh_use_key: true,
        ..Default::default()
    };
    // Sin aceptar claves nuevas, un servidor desconocido se rechaza.
    let e = Session::open(profile.clone(), String::new(), phrase.clone()).await.err().unwrap();
    assert!(format!("{e:#}").contains("Host key verification failed"), "{e:#}");
    profile.ssh_accept_new = true;
    assert!(Session::open(profile.clone(), String::new(), "mala".into()).await.is_err());

    let s = Session::open(profile, String::new(), phrase).await.unwrap();
    let local = s.tunnel.as_ref().unwrap().local_port;
    let r = s.run("SELECT 1", 10).await.unwrap();
    assert_eq!(r[0].rows[0][0].as_deref(), Some("1"));

    let other = s.clone();
    let slow = tokio::spawn(async move { other.run("SELECT pg_sleep(30)", 1).await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    s.cancel().await.unwrap();
    assert!(slow.await.unwrap().is_err());

    let dump = std::env::temp_dir().join(format!("pgmrt-ssh-{}.dump", std::process::id()));
    transfer::run_tool(&s, transfer::Tool::Backup, &dump).await.unwrap();
    std::fs::remove_file(dump).unwrap();

    // Al soltar la sesión se cierra el túnel.
    drop(s);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(std::net::TcpStream::connect(("127.0.0.1", local)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn compare_copy_scripts_search_and_reports() {
    use pg_manager_rt::core::{compare, db, format, migrate, reports};
    let Ok(port) = std::env::var("PGMRT_TEST_PORT") else {
        eprintln!("omitida: defina PGMRT_TEST_PORT");
        return;
    };
    let base = Profile { port: port.parse().unwrap(), ssl_mode: "disable".into(), ..Default::default() };
    let admin = Session::open(base.clone(), String::new(), String::new()).await.unwrap();
    for name in ["rt12_a", "rt12_b"] {
        admin.run(&format!("DROP DATABASE IF EXISTS {name}"), 0).await.unwrap();
        admin.run(&format!("CREATE DATABASE {name}"), 0).await.unwrap();
    }
    let open = |db: &str| Session::open(Profile { database: db.into(), ..base.clone() }, String::new(), String::new());
    let (a, b) = (open("rt12_a").await.unwrap(), open("rt12_b").await.unwrap());

    // Archivo de script, todo o nada.
    let list = migrate::script_statements(
        "create schema v; create table v.\"Doc\"(id serial primary key, nombre text not null default 'x', n int,
             doble int generated always as (n * 2) stored);
         create index on v.\"Doc\"(nombre);
         create view v.vista as select nombre from v.\"Doc\";
         create function v.f() returns int language sql as 'select 1 /* marcador_zz */';
         create function v.t() returns trigger language plpgsql as $$ begin return new; end $$;
         create trigger disparo before insert on v.\"Doc\" for each row execute procedure v.t();
         insert into v.\"Doc\"(nombre, n) values ('a', 1), (E'b\\tc', null);",
    )
    .unwrap();
    let run = migrate::run_statements(&a.editor, &list, true, true, Default::default()).await.unwrap();
    assert!(run.committed && run.errors.is_empty(), "{:?}", run.errors);
    let bad = vec!["create table z(a int)".to_string(), "select 1/0".to_string()];
    let run = migrate::run_statements(&a.editor, &bad, true, true, Default::default()).await.unwrap();
    assert!(!run.committed && run.errors.len() == 1);
    assert!(a.run("select * from z", 1).await.is_err());

    // Árbol: índices y disparadores, con su DDL.
    let objects = catalog::objects(&a.meta, "v", a.version).await.unwrap();
    for kind in [catalog::ObjectKind::Index, catalog::ObjectKind::Trigger] {
        let found = objects.iter().find(|o| o.kind == kind).unwrap().clone();
        let details = catalog::details(&a.meta, found, a.version).await.unwrap();
        assert!(details.ddl.starts_with("CREATE"), "{}", details.ddl);
    }

    // Comparar: el script propuesto deja el destino igual.
    let read = |s: Session| async move { compare::load(&s.extra_connection().await.unwrap(), s.version).await.unwrap() };
    let diff = compare::diff(&read(a.clone()).await, &read(b.clone()).await);
    assert!(!diff.changes.is_empty());
    let trial = open("rt12_b").await.unwrap();
    // El disparador no forma parte de la comparación.
    db::run(&trial.editor, "BEGIN", 0).await.unwrap();
    db::run(&trial.editor, &diff.script, 0).await.unwrap_or_else(|e| panic!("{e:#}\n{}", diff.script));
    db::run(&trial.editor, "ROLLBACK", 0).await.unwrap();

    // Copiar la tabla con sus datos; la secuencia sigue donde quedó.
    let message = migrate::copy_table(&a, &b, "v", "Doc", false).await.unwrap();
    assert!(message.starts_with("Copiadas 2 filas"), "{message}");
    assert!(migrate::copy_table(&a, &b, "v", "Doc", false).await.is_err());
    b.run("insert into v.\"Doc\"(nombre) values ('z')", 0).await.unwrap();
    let r = b.run("select id, nombre, doble from v.\"Doc\" order by id", 10).await.unwrap();
    assert_eq!(r[0].rows.len(), 3);
    assert_eq!(r[0].rows[2][0].as_deref(), Some("3"));
    assert_eq!(r[0].rows[1][1].as_deref(), Some("b\tc"));

    // Búsqueda, tamaños, extensiones y parámetros.
    let found = a.run(&reports::search("MARCADOR_ZZ", a.version), 100).await.unwrap();
    assert_eq!(found[0].rows[0][0].as_deref(), Some("En la función"));
    let found = a.run(&reports::search("nombre", a.version), 100).await.unwrap();
    assert!(found[0].rows.len() >= 2);
    assert_eq!(a.run(reports::SIZES, 100).await.unwrap().len(), 2);
    assert!(!a.run(reports::EXTENSIONS, 1000).await.unwrap()[0].rows.is_empty());
    assert!(!a.run(reports::SETTINGS, 1000).await.unwrap()[0].rows.is_empty());

    // El formato no cambia el resultado de una consulta real.
    let q = "select d.id,(select count(*) from v.\"Doc\" x where x.id=d.id) n from v.\"Doc\" d left join v.\"Doc\" e on e.id=d.id and e.n between 0 and 9 order by 1";
    assert_eq!(a.run(q, 10).await.unwrap()[0].rows, a.run(&format::format(q), 10).await.unwrap()[0].rows);
}

#[tokio::test]
async fn edit_rows_of_a_result() {
    use pg_manager_rt::core::result::{self, Edit, Kind};
    let Ok(port) = std::env::var("PGMRT_TEST_PORT") else {
        eprintln!("omitida: defina PGMRT_TEST_PORT");
        return;
    };
    let p = Profile { port: port.parse().unwrap(), database: "postgres".into(), user: "postgres".into(), ssl_mode: "disable".into(), ..Default::default() };
    let s = Session::open(p, String::new(), String::new()).await.unwrap();
    s.run(
        "DROP SCHEMA IF EXISTS ed CASCADE; CREATE SCHEMA ed;
         CREATE TABLE ed.\"Usuario\"(id serial PRIMARY KEY, nombre text NOT NULL, activo boolean, saldo numeric(10,2) DEFAULT 5, doble numeric GENERATED ALWAYS AS (saldo * 2) STORED, alta date);
         CREATE TABLE ed.sin(a int); CREATE VIEW ed.v AS SELECT * FROM ed.\"Usuario\";
         INSERT INTO ed.\"Usuario\"(nombre, activo) VALUES ('ana', true), ('luis', NULL)",
        0,
    )
    .await
    .unwrap();
    let q = "SELECT nombre AS n, id, activo, saldo, doble, 1 + 1 AS extra, alta FROM ed.\"Usuario\" ORDER BY id";
    let mut rows = s.run(q, 100).await.unwrap().remove(0).rows;
    let meta = result::describe(&s, q).await.unwrap();
    assert_eq!(meta.kinds, [Kind::Text, Kind::Number, Kind::Bool, Kind::Number, Kind::Number, Kind::Number, Kind::Text]);
    let source = meta.source.expect("editable");
    assert_eq!(source.editable, [true, true, true, true, false, false, true]);

    // Modificar: se usa el nombre real de la columna y vuelve lo calculado.
    let change = Edit::Update(0, [(0, Some("O'Ana".to_string())), (2, Some("f".to_string())), (3, Some("7".to_string()))].into());
    let returned = result::apply(&s, &result::statement(&source, &rows, &change).unwrap()).await.unwrap().unwrap();
    result::merge(&source, &mut rows[0], returned);
    let expected = [Some("O'Ana"), Some("1"), Some("f"), Some("7.00"), Some("14.00"), Some("2"), None];
    assert_eq!(rows[0], expected.map(|v| v.map(str::to_string)));

    // Añadir: lo no escrito toma su valor por defecto.
    let insert = Edit::Insert([(0, Some("eva".to_string()))].into());
    let returned = result::apply(&s, &result::statement(&source, &rows, &insert).unwrap()).await.unwrap().unwrap();
    let mut added = vec![None; 7];
    result::merge(&source, &mut added, returned);
    assert_eq!((added[1].as_deref(), added[3].as_deref()), (Some("3"), Some("5.00")));

    // Recargar ve lo cambiado por otro; guardar sobre un valor viejo no.
    s.run("UPDATE ed.\"Usuario\" SET nombre = 'luis2' WHERE id = 2", 0).await.unwrap();
    let stale = Edit::Update(1, [(0, Some("x".to_string()))].into());
    assert!(result::apply(&s, &result::statement(&source, &rows, &stale).unwrap()).await.is_err());
    let returned = result::apply(&s, &result::statement(&source, &rows, &Edit::Reload(1)).unwrap()).await.unwrap().unwrap();
    result::merge(&source, &mut rows[1], returned);
    assert_eq!(rows[1][0].as_deref(), Some("luis2"));

    // Dentro de una transacción un error no la anula.
    s.run("BEGIN", 0).await.unwrap();
    let null_name = Edit::Update(1, [(0, None)].into());
    assert!(result::apply(&s, &result::statement(&source, &rows, &null_name).unwrap()).await.is_err());
    assert!(result::describe(&s, "select * from no_existe").await.is_err());
    let delete = Edit::Delete(1);
    assert!(result::apply(&s, &result::statement(&source, &rows, &delete).unwrap()).await.unwrap().is_none());
    s.commit().await.unwrap();
    assert_eq!(s.run("SELECT * FROM ed.\"Usuario\"", 9).await.unwrap()[0].count, 2);

    for (query, why) in [
        ("SELECT * FROM ed.v", "vista"),
        ("SELECT nombre FROM ed.\"Usuario\"", "clave"),
        ("SELECT * FROM ed.sin", "clave"),
        ("SELECT a.id, b.nombre FROM ed.\"Usuario\" a, ed.\"Usuario\" b", "más de una vez"),
        ("SELECT u.id, s.a FROM ed.\"Usuario\" u, ed.sin s", "varias tablas"),
        ("SELECT count(*) FROM ed.sin", "directamente"),
    ] {
        let meta = result::describe(&s, query).await.unwrap();
        assert!(meta.source.is_none() && meta.read_only.contains(why), "{query}: {}", meta.read_only);
    }
}

#[tokio::test]
async fn compile_a_function() {
    use pg_manager_rt::core::routine::{self, Loaded};
    let Ok(port) = std::env::var("PGMRT_TEST_PORT") else {
        eprintln!("omitida: defina PGMRT_TEST_PORT");
        return;
    };
    let p = Profile { port: port.parse().unwrap(), database: "postgres".into(), user: "postgres".into(), ssl_mode: "disable".into(), ..Default::default() };
    let s = Session::open(p, String::new(), String::new()).await.unwrap();
    s.run(
        "DROP SCHEMA IF EXISTS fx CASCADE; CREATE SCHEMA fx;
         CREATE FUNCTION fx.f(a int) RETURNS int LANGUAGE plpgsql AS $$\nBEGIN\n  RETURN a;\nEND $$",
        0,
    )
    .await
    .unwrap();
    let list = catalog::objects(&s.meta, "fx", s.version).await.unwrap();
    s.meta.batch_execute("SET search_path = pg_catalog").await.unwrap();
    let read = || async { catalog::details(&s.meta, list[0].clone(), s.version).await.unwrap().ddl };
    let loaded = Loaded { oid: list[0].oid, definition: read().await };
    let changed = loaded.definition.replace("RETURN a;", "RETURN a + 1;");
    assert!(loaded.definition.contains("$body$\nBEGIN\n  RETURN a;"), "{}", loaded.definition);

    // Comprobar no guarda nada.
    let done = routine::compile(s.clone(), &changed, &loaded, false).await.unwrap();
    assert!(!done.another);
    assert_eq!(read().await, loaded.definition);

    // Un error de sintaxis se informa y tampoco guarda.
    let broken = loaded.definition.replace("RETURN a;", "RETURN a +;\n  IF THEN");
    let failure = routine::compile(s.clone(), &broken, &loaded, true).await.unwrap_err();
    assert!(failure.message.contains("syntax"), "{}", failure.message);
    assert_eq!(read().await, loaded.definition);
    let header = loaded.definition.replacen("RETURNS INTEGER", "RETURNZ INTEGER", 1);
    assert!(routine::compile(s.clone(), &header, &loaded, false).await.unwrap_err().line.is_some());
    // Ni se puede añadir otra sentencia.
    let two = format!("{changed}\nDROP SCHEMA fx CASCADE;");
    assert!(routine::compile(s.clone(), &two, &loaded, true).await.is_err());

    routine::compile(s.clone(), &changed, &loaded, true).await.unwrap();
    assert!(read().await.contains("a + 1"));
    // Lo que se abrió ya no es lo que hay: no se pisa.
    let stale = routine::compile(s.clone(), &changed, &loaded, true).await.unwrap_err();
    assert!(stale.message.contains("cambió"), "{}", stale.message);
    let current = Loaded { definition: read().await, ..loaded };
    let other = current.definition.replace("a INTEGER", "a INTEGER, b INTEGER");
    assert!(routine::compile(s.clone(), &other, &current, false).await.unwrap().another);
}

#[tokio::test]
async fn alter_a_sequence() {
    use pg_manager_rt::core::{edit, sequence};
    let Ok(port) = std::env::var("PGMRT_TEST_PORT") else {
        eprintln!("omitida: defina PGMRT_TEST_PORT");
        return;
    };
    let p = Profile { port: port.parse().unwrap(), database: "postgres".into(), user: "postgres".into(), ssl_mode: "disable".into(), ..Default::default() };
    let s = Session::open(p, String::new(), String::new()).await.unwrap();
    s.run(
        "DROP SCHEMA IF EXISTS sq CASCADE; DROP SCHEMA IF EXISTS sq2 CASCADE; CREATE SCHEMA sq; CREATE SCHEMA sq2;
         CREATE TABLE sq.bulto(idbulto serial, otro int, ident int GENERATED ALWAYS AS IDENTITY);
         INSERT INTO sq.bulto DEFAULT VALUES; INSERT INTO sq.bulto DEFAULT VALUES",
        0,
    )
    .await
    .unwrap();
    let oid = |name: &str| {
        let q = format!("SELECT '{name}'::regclass::oid::int8");
        let s = s.clone();
        async move { s.run(&q, 1).await.unwrap()[0].rows[0][0].clone().unwrap().parse::<u32>().unwrap() }
    };
    let id = oid("sq.bulto_idbulto_seq").await;
    let before = sequence::load(&s.meta, id).await.unwrap();
    assert_eq!((before.next.as_str(), before.increment.as_str(), before.owner.as_str()), ("3", "1", "sq.bulto.idbulto"));
    assert!(before.ddl().contains("AS INTEGER") && before.ddl().contains("OWNED BY sq.bulto.idbulto"));
    assert!(sequence::load(&s.meta, oid("sq.bulto_ident_seq").await).await.unwrap().identity);

    let after = sequence::SequenceProps {
        next: "100".into(),
        start: "5".into(),
        increment: "10".into(),
        max: "5000".into(),
        cache: "3".into(),
        cycle: true,
        owner: String::new(),
        comment: "bultos de 'prueba'".into(),
        schema: "sq2".into(),
        name: "Nueva".into(),
        ..before.clone()
    };
    edit::apply(&s, &after.changes(&before).unwrap(), true, false).await.unwrap();
    assert_eq!(sequence::load(&s.meta, id).await.unwrap(), after);
    // Valores imposibles: no se cambia nada.
    let bad = sequence::SequenceProps { min: "9000".into(), ..after.clone() };
    assert!(edit::apply(&s, &bad.changes(&after).unwrap(), true, false).await.is_err());
    assert_eq!(sequence::load(&s.meta, id).await.unwrap(), after);
}
