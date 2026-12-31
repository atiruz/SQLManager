//! Diagrama de un esquema: sus tablas, columnas y claves foráneas, ya
//! colocados. Las interfaces solo dibujan, así todas se ven igual.
use crate::i18n::{fill, tr};
use super::db::describe;
use anyhow::{bail, Result};
use std::collections::{BTreeMap, HashMap};
use tokio_postgres::Client;

pub const HEADER: f64 = 26.0;
pub const ROW: f64 = 18.0;
/// Margen del lienzo y separaciones.
const EDGE: f64 = 30.0;
const GAP_X: f64 = 90.0;
const GAP_Y: f64 = 28.0;
const TALLEST: f64 = 1600.0;
const WIDEST: f64 = 1800.0;
const MOST: usize = 300;

#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct DiagramColumn {
    pub name: String,
    pub kind: String,
    pub primary: bool,
    pub foreign: bool,
}

#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct DiagramTable {
    pub oid: u32,
    pub schema: String,
    pub name: String,
    /// «nombre», o «esquema.nombre» si es de otro esquema.
    pub title: String,
    pub columns: Vec<DiagramColumn>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Curva de Bézier de la columna que referencia a la referenciada.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DiagramLink {
    pub name: String,
    pub from: u32,
    pub to: u32,
    pub x1: f64,
    pub y1: f64,
    pub cx1: f64,
    pub cy1: f64,
    pub cx2: f64,
    pub cy2: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct Diagram {
    pub tables: Vec<DiagramTable>,
    pub links: Vec<DiagramLink>,
    pub width: f64,
    pub height: f64,
}

/// Una clave foránea: tablas por oid y número de su primera columna.
struct Reference {
    name: String,
    from: u32,
    from_column: i16,
    to: u32,
    to_column: i16,
}

const TABLES: &str = "
WITH mine AS (
    SELECT c.oid FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = $1 AND c.relkind IN ('r','p') AND NOT c.relispartition
), shown AS (
    SELECT oid FROM mine
    UNION SELECT confrelid FROM pg_catalog.pg_constraint WHERE contype = 'f' AND conrelid IN (SELECT oid FROM mine)
)
SELECT c.oid, n.nspname::text, c.relname::text, a.attnum, a.attname::text,
       pg_catalog.format_type(a.atttypid, a.atttypmod),
       COALESCE(a.attnum = ANY(p.conkey), false)
  FROM shown s JOIN pg_catalog.pg_class c ON c.oid = s.oid
  JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
  LEFT JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
  LEFT JOIN pg_catalog.pg_constraint p ON p.conrelid = c.oid AND p.contype = 'p'
 ORDER BY n.nspname <> $1, c.relname, a.attnum";

const REFERENCES: &str = "
SELECT k.conname::text, k.conrelid, k.conkey[1], k.confrelid, k.confkey[1]
  FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid = k.conrelid
  JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
 WHERE k.contype = 'f' AND n.nspname = $1 AND NOT c.relispartition
 ORDER BY k.conname";

pub async fn load(client: &Client, schema: &str) -> Result<Diagram> {
    let rows = client.query(TABLES, &[&schema]).await.map_err(describe)?;
    let references: Vec<Reference> = client
        .query(REFERENCES, &[&schema])
        .await
        .map_err(describe)?
        .iter()
        .map(|r| Reference { name: r.get(0), from: r.get(1), from_column: r.get(2), to: r.get(3), to_column: r.get(4) })
        .collect();
    let mut tables: Vec<DiagramTable> = Vec::new();
    // Posición de cada columna dentro de su tabla, por número.
    let mut places: HashMap<(u32, i16), usize> = HashMap::new();
    for row in &rows {
        let oid: u32 = row.get(0);
        if tables.last().is_none_or(|t| t.oid != oid) {
            let (own, name): (String, String) = (row.get(1), row.get(2));
            let title = if own == schema { name.clone() } else { format!("{own}.{name}") };
            tables.push(DiagramTable { oid, schema: own, name, title, ..Default::default() });
        }
        let Some(number) = row.get::<_, Option<i16>>(3) else { continue };
        let Some(table) = tables.last_mut() else { continue };
        places.insert((oid, number), table.columns.len());
        table.columns.push(DiagramColumn {
            name: row.get(4),
            kind: super::format::type_name(&row.get::<_, String>(5)),
            primary: row.get(6),
            foreign: references.iter().any(|r| r.from == oid && r.from_column == number),
        });
    }
    if tables.len() > MOST {
        bail!("{}", fill(tr("El esquema tiene {} tablas; el diagrama admite hasta {}"), &[&tables.len(), &MOST]));
    }
    Ok(arrange(tables, &references, &places))
}

/// Las referenciadas quedan a la izquierda de quienes las referencian; las
/// que no tienen relaciones, en una rejilla debajo.
fn arrange(mut tables: Vec<DiagramTable>, references: &[Reference], places: &HashMap<(u32, i16), usize>) -> Diagram {
    for t in &mut tables {
        let longest = t.columns.iter().map(|c| c.name.chars().count() + c.kind.chars().count()).max().unwrap_or(0);
        t.width = (longest.max(t.title.chars().count()) as f64 * 7.0 + 56.0).clamp(170.0, 380.0);
        t.height = HEADER + ROW * t.columns.len() as f64 + 6.0;
    }
    let index: HashMap<u32, usize> = tables.iter().enumerate().map(|(i, t)| (t.oid, i)).collect();
    let edges: Vec<(usize, usize, &Reference)> =
        references.iter().filter_map(|r| Some((*index.get(&r.from)?, *index.get(&r.to)?, r))).collect();
    let mut uses = vec![Vec::new(); tables.len()];
    let mut linked = vec![false; tables.len()];
    for &(from, to, _) in &edges {
        linked[from] = true;
        linked[to] = true;
        if from != to {
            uses[from].push(to);
        }
    }

    fn level(i: usize, uses: &[Vec<usize>], known: &mut [Option<usize>], path: &mut [bool]) -> usize {
        if let Some(n) = known[i] {
            return n;
        }
        path[i] = true;
        let mut n = 0;
        for &to in &uses[i] {
            // Un ciclo de claves no sube de nivel.
            if !path[to] {
                n = n.max(1 + level(to, uses, known, path));
            }
        }
        path[i] = false;
        known[i] = Some(n);
        n
    }
    let mut known = vec![None; tables.len()];
    let mut path = vec![false; tables.len()];
    let mut levels: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in (0..tables.len()).filter(|&i| linked[i]) {
        levels.entry(level(i, &uses, &mut known, &mut path)).or_default().push(i);
    }

    let (mut x, mut bottom) = (EDGE, EDGE);
    for list in levels.into_values() {
        // Cerca de la altura de lo que referencian, para cruzar menos líneas.
        let mut ordered: Vec<(f64, usize)> = list
            .into_iter()
            .map(|i| {
                let ys: Vec<f64> = uses[i].iter().map(|&to| tables[to].y).filter(|&y| y > 0.0).collect();
                let middle = if ys.is_empty() { f64::MAX } else { ys.iter().sum::<f64>() / ys.len() as f64 };
                (middle, i)
            })
            .collect();
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let (mut y, mut widest) = (EDGE, 0.0f64);
        for (_, i) in ordered {
            if y > EDGE && y + tables[i].height > TALLEST {
                x += widest + GAP_X;
                (y, widest) = (EDGE, 0.0);
            }
            (tables[i].x, tables[i].y) = (x, y);
            y += tables[i].height + GAP_Y;
            widest = widest.max(tables[i].width);
            bottom = bottom.max(y);
        }
        x += widest + GAP_X;
    }

    let top = if bottom > EDGE { bottom + GAP_Y } else { EDGE };
    let (mut x, mut y, mut tallest) = (EDGE, top, 0.0f64);
    for i in (0..tables.len()).filter(|&i| !linked[i]) {
        if x > EDGE && x + tables[i].width > WIDEST {
            y += tallest + GAP_Y;
            (x, tallest) = (EDGE, 0.0);
        }
        (tables[i].x, tables[i].y) = (x, y);
        x += tables[i].width + GAP_Y;
        tallest = tallest.max(tables[i].height);
    }

    let links = edges
        .iter()
        .map(|&(from, to, r)| {
            let height = |i: usize, column: i16| {
                let t = &tables[i];
                match places.get(&(t.oid, column)) {
                    Some(&row) => t.y + HEADER + ROW * row as f64 + ROW / 2.0 + 2.0,
                    None => t.y + HEADER / 2.0,
                }
            };
            let (a, b) = (&tables[from], &tables[to]);
            let (y1, y2) = (height(from, r.from_column), height(to, r.to_column));
            let (x1, x2, d1, d2) = if b.x + b.width < a.x {
                (a.x, b.x + b.width, -1.0, 1.0)
            } else if a.x + a.width < b.x {
                (a.x + a.width, b.x, 1.0, -1.0)
            } else {
                // Misma columna (o la propia tabla): rodea por la derecha.
                (a.x + a.width, b.x + b.width, 1.0, 1.0)
            };
            let bend = ((x2 - x1).abs() / 2.0).clamp(36.0, 140.0);
            DiagramLink {
                name: r.name.clone(),
                from: from as u32,
                to: to as u32,
                x1,
                y1,
                cx1: x1 + d1 * bend,
                cy1: y1,
                cx2: x2 + d2 * bend,
                cy2: y2,
                x2,
                y2,
            }
        })
        .collect::<Vec<_>>();
    let right = tables.iter().map(|t| t.x + t.width).fold(0.0, f64::max);
    let low = tables.iter().map(|t| t.y + t.height).fold(0.0, f64::max);
    Diagram { width: right + EDGE + 60.0, height: low + EDGE, tables, links }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(oid: u32) -> DiagramTable {
        DiagramTable { oid, title: format!("t{oid}"), columns: vec![DiagramColumn::default(); 3], ..Default::default() }
    }

    fn reference(from: u32, to: u32) -> Reference {
        Reference { name: format!("fk{from}{to}"), from, from_column: 1, to, to_column: 1 }
    }

    #[test]
    fn referenced_tables_go_to_the_left_and_nothing_overlaps() {
        // 1 → 2 → 3, un ciclo 4 ⇄ 5, una que se referencia sola y otra suelta.
        let refs = [reference(1, 2), reference(2, 3), reference(4, 5), reference(5, 4), reference(6, 6)];
        let d = arrange((1..=7).map(table).collect(), &refs, &HashMap::new());
        assert!(d.tables[2].x < d.tables[1].x && d.tables[1].x < d.tables[0].x);
        assert_eq!(d.links.len(), 5);
        assert!(d.tables[6].y > d.tables[0].y);
        for (i, a) in d.tables.iter().enumerate() {
            assert!(a.x + a.width <= d.width && a.y + a.height <= d.height);
            for b in &d.tables[i + 1..] {
                let apart = a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
                assert!(apart, "{} y {}", a.title, b.title);
            }
        }
    }
}
