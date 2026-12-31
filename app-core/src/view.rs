//! Filtro, orden, agrupación y totales sobre las filas ya cargadas.
use crate::i18n::{tr};
use std::cmp::Ordering;

pub type Row = Vec<Option<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agg {
    Count,
    Sum,
    Avg,
    Min,
    Max,
}

impl Agg {
    pub const ALL: [Agg; 5] = [Agg::Count, Agg::Sum, Agg::Avg, Agg::Min, Agg::Max];

    pub fn label(self) -> &'static str {
        match self {
            Agg::Count => tr("Conteo"),
            Agg::Sum => tr("Suma"),
            Agg::Avg => tr("Promedio"),
            Agg::Min => tr("Mínimo"),
            Agg::Max => tr("Máximo"),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Options {
    /// Texto que debe contener alguna celda.
    pub filter: String,
    /// Columnas que deben tener exactamente ese valor.
    pub equals: Vec<(usize, Option<String>)>,
    /// (columna, ascendente)
    pub sort: Option<(usize, bool)>,
    pub groups: Vec<usize>,
    pub totals: Vec<(usize, Agg)>,
    /// Los grupos salen cerrados; solo está abierto este y los que lo contienen.
    pub open: String,
    /// Grupos ordenados de mayor a menor.
    pub groups_descending: bool,
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Group { depth: usize, column: usize, value: Option<String>, key: String, count: usize, totals: Vec<(usize, Agg, String)> },
    Row(usize),
}

pub struct View {
    pub lines: Vec<Line>,
    /// Filas que pasan el filtro, ya ordenadas.
    pub rows: Vec<usize>,
    pub totals: Vec<(usize, Agg, String)>,
}

/// Número decimal exacto como (entero, decimales); evita errores de coma flotante.
fn decimal(s: &str) -> Option<(i128, u32)> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let digits = int.strip_prefix('-').unwrap_or(int);
    if digits.is_empty() || !digits.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) || frac.len() > 18 {
        return None;
    }
    Some((format!("{int}{frac}").parse().ok()?, frac.len() as u32))
}

fn number(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Los nulos van al final en orden ascendente.
fn compare(a: &Option<String>, b: &Option<String>, numeric: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if numeric => match (decimal(a), decimal(b)) {
            (Some((x, s)), Some((y, t))) if s == t => x.cmp(&y),
            _ => number(a).partial_cmp(&number(b)).unwrap_or(Ordering::Equal),
        },
        (Some(a), Some(b)) => a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)),
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

fn is_numeric(rows: &[Row], column: usize) -> bool {
    let mut any = false;
    rows.iter().filter_map(|r| r[column].as_deref()).all(|v| {
        any = true;
        number(v).is_some()
    }) && any
}

fn exact_sum(values: &[&str]) -> Option<String> {
    let parsed: Option<Vec<(i128, u32)>> = values.iter().map(|v| decimal(v)).collect();
    let parsed = parsed?;
    let scale = parsed.iter().map(|p| p.1).max().unwrap_or(0);
    let mut total: i128 = 0;
    for (n, s) in parsed {
        total = total.checked_add(n.checked_mul(10i128.checked_pow(scale - s)?)?)?;
    }
    if scale == 0 {
        return Some(total.to_string());
    }
    let unit = 10u128.pow(scale);
    let sign = if total < 0 { "-" } else { "" };
    let abs = total.unsigned_abs();
    Some(format!("{sign}{}.{:0width$}", abs / unit, abs % unit, width = scale as usize))
}

fn short(n: f64) -> String {
    let text = format!("{n:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn total(rows: &[Row], indexes: &[usize], column: usize, agg: Agg) -> String {
    let values: Vec<&str> = indexes.iter().filter_map(|&i| rows[i][column].as_deref()).collect();
    if agg == Agg::Count {
        return values.len().to_string();
    }
    let numbers: Option<Vec<f64>> = values.iter().map(|v| number(v)).collect();
    let numeric = numbers.as_ref().is_some_and(|n| !n.is_empty());
    match agg {
        Agg::Min | Agg::Max => {
            // Fechas y textos también tienen mínimo y máximo.
            let pick = |a: &&str, b: &&str| compare(&Some(a.to_string()), &Some(b.to_string()), numeric);
            let found = if agg == Agg::Min {
                values.iter().copied().min_by(pick)
            } else {
                values.iter().copied().max_by(pick)
            };
            found.unwrap_or("—").to_string()
        }
        _ if !numeric => "—".into(),
        Agg::Sum => exact_sum(&values).unwrap_or_else(|| short(numbers.unwrap_or_default().iter().sum())),
        _ => {
            let n = numbers.unwrap_or_default();
            short(n.iter().sum::<f64>() / n.len() as f64)
        }
    }
}

fn totals(rows: &[Row], indexes: &[usize], wanted: &[(usize, Agg)]) -> Vec<(usize, Agg, String)> {
    wanted.iter().map(|&(c, a)| (c, a, total(rows, indexes, c, a))).collect()
}

pub fn build(rows: &[Row], o: &Options) -> View {
    let needle = o.filter.to_lowercase();
    let mut shown: Vec<usize> = (0..rows.len())
        .filter(|&i| needle.is_empty() || rows[i].iter().flatten().any(|v| v.to_lowercase().contains(&needle)))
        .filter(|&i| o.equals.iter().all(|(c, v)| &rows[i][*c] == v))
        .collect();
    let mut keys: Vec<(usize, bool)> = o.groups.iter().map(|&c| (c, !o.groups_descending)).collect();
    keys.extend(o.sort);
    let keys: Vec<(usize, bool, bool)> = keys.into_iter().map(|(c, up)| (c, up, is_numeric(rows, c))).collect();
    if !keys.is_empty() {
        shown.sort_by(|&a, &b| {
            keys.iter().fold(Ordering::Equal, |acc, &(c, up, numeric)| {
                acc.then_with(|| {
                    let order = compare(&rows[a][c], &rows[b][c], numeric);
                    if up { order } else { order.reverse() }
                })
            })
        });
    }
    let mut lines = Vec::new();
    group(rows, &shown, o, 0, "", &mut lines);
    let totals = totals(rows, &shown, &o.totals);
    View { lines, rows: shown, totals }
}

fn group(rows: &[Row], indexes: &[usize], o: &Options, depth: usize, parent: &str, out: &mut Vec<Line>) {
    let Some(&column) = o.groups.get(depth) else {
        out.extend(indexes.iter().map(|&i| Line::Row(i)));
        return;
    };
    for run in indexes.chunk_by(|&a, &b| rows[a][column] == rows[b][column]) {
        let value = rows[run[0]][column].clone();
        let key = child_key(parent, column, &value);
        out.push(Line::Group {
            depth,
            column,
            value,
            key: key.clone(),
            count: run.len(),
            totals: totals(rows, run, &o.totals),
        });
        if is_open(&o.open, &key) {
            group(rows, run, o, depth + 1, &key, out);
        }
    }
}

/// `\u{2}` cierra cada tramo para que un valor no pase por prefijo de otro.
fn child_key(parent: &str, column: usize, value: &Option<String>) -> String {
    format!("{parent}{column}={value:?}\u{2}")
}

pub fn is_open(open: &str, key: &str) -> bool {
    open.starts_with(key)
}

/// El grupo más interno de una fila, para abrir el camino hasta ella.
pub fn path(row: &Row, groups: &[usize]) -> String {
    groups.iter().fold(String::new(), |parent, &c| child_key(&parent, c, &row[c]))
}

/// Grupo que contiene a `key`; vacío si es de primer nivel.
pub fn parent(key: &str) -> &str {
    let body = key.strip_suffix('\u{2}').unwrap_or(key);
    body.rfind('\u{2}').map_or("", |i| &key[..=i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        [("b", "10"), ("a", "0.1"), ("b", "9"), ("a", "0.2")]
            .iter()
            .map(|(g, n)| vec![Some(g.to_string()), Some(n.to_string())])
            .collect()
    }

    #[test]
    fn sorts_numbers_and_sums_exactly() {
        let o = Options { sort: Some((1, true)), totals: vec![(1, Agg::Sum), (0, Agg::Count)], ..Default::default() };
        let v = build(&rows(), &o);
        assert_eq!(v.rows, [1, 3, 2, 0]);
        assert_eq!(v.totals[0].2, "19.3");
        assert_eq!(v.totals[1].2, "4");
    }

    #[test]
    fn groups_start_closed_and_only_one_path_opens() {
        let mut o = Options { groups: vec![0], totals: vec![(1, Agg::Sum)], ..Default::default() };
        let v = build(&rows(), &o);
        let Line::Group { count, totals, .. } = &v.lines[0] else { panic!("sin grupo") };
        assert_eq!((*count, totals[0].2.as_str()), (2, "0.3"));
        assert_eq!(v.lines.len(), 2);
        // Se abre el grupo de la fila 2 («b») y el otro sigue cerrado.
        o.open = path(&rows()[2], &o.groups);
        let v = build(&rows(), &o);
        assert_eq!(v.lines[2..], [Line::Row(0), Line::Row(2)]);
        assert!(matches!(&v.lines[1], Line::Group { key, .. } if is_open(&o.open, key)));
        assert_eq!(parent(&o.open), "");
        o.groups = vec![0, 1];
        let inner = path(&rows()[2], &o.groups);
        assert_eq!(parent(&inner), path(&rows()[2], &[0]));
        o.groups = vec![0];
        o.groups_descending = true;
        let v = build(&rows(), &o);
        assert!(matches!(&v.lines[0], Line::Group { value: Some(x), .. } if x == "b"));
        o.equals = vec![(0, Some("b".into()))];
        assert_eq!(build(&rows(), &o).rows, [0, 2]);
    }
}
