//! Reading the sheets of an `.xlsx` workbook as tri-planner reads them with openpyxl (`load_workbook(read_only=True,
//! data_only=True)`, then `iter_rows(values_only=True)`): each cell's value as openpyxl gives it, so the import sees
//! the same numbers, text, booleans and dates.
//!
//! What openpyxl does and this does too:
//!
//! - Sheets are found from `[Content_Types].xml` (the workbook part), the workbook's relationships and its `<sheets>`,
//!   in workbook order. Only the sheets the caller asks for are read.
//! - A number is an integer unless its text has `.`, `E` or `e`. A number whose cell style has a date format (built-in
//!   or custom, by openpyxl's `is_date_format`) is a date and time from Excel's serial days (the 1900 system with its
//!   leap-year bug, or the 1904 system when the workbook says so); below 1 it is a time of day, and with an elapsed-time
//!   format (`[h]:mm`) a duration.
//! - Shared strings (with `x005F_` removed), inline strings and formula strings are text, `t="b"` a boolean, `t="e"`
//!   the error's text, and `t="d"` an ISO 8601 date.
//! - Rows and columns are placed by their `r` references (or counted when absent), rows missing in the file are empty,
//!   and the sheet's `<dimension>` bounds the rows and columns read.
//!
//! Failing to open the package (not a zip, no workbook part, a broken workbook, relationships or styles part) is
//! [`XlsxError::NotAWorkbook`]; failing while reading a sheet is [`XlsxError::Unreadable`]. Each part is read at most
//! [`MAX_PART_BYTES`] uncompressed, so a small zip can't expand without limit.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// The most bytes one part of the workbook may hold uncompressed.
pub const MAX_PART_BYTES: u64 = 128 * 1024 * 1024;

/// A cell's value, as openpyxl gives it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Empty,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Date(NaiveDate),
    DateTime(NaiveDateTime),
    Time(NaiveTime),
    /// An elapsed time, in seconds.
    Duration(f64),
}

impl Value {
    /// Python's `str()` of the value.
    pub fn python_str(&self) -> String {
        match self {
            Value::Empty => "None".to_owned(),
            Value::Bool(true) => "True".to_owned(),
            Value::Bool(false) => "False".to_owned(),
            Value::Int(n) => n.to_string(),
            Value::Float(x) => python_float_repr(*x),
            Value::Text(s) => s.clone(),
            Value::Date(d) => d.format("%Y-%m-%d").to_string(),
            Value::DateTime(t) => {
                let micros = t.and_utc().timestamp_subsec_micros();
                if micros == 0 {
                    t.format("%Y-%m-%d %H:%M:%S").to_string()
                } else {
                    format!("{}.{micros:06}", t.format("%Y-%m-%d %H:%M:%S"))
                }
            }
            Value::Time(t) => {
                let micros = t.and_utc_micros();
                if micros == 0 {
                    t.format("%H:%M:%S").to_string()
                } else {
                    format!("{}.{micros:06}", t.format("%H:%M:%S"))
                }
            }
            Value::Duration(seconds) => python_timedelta_str(*seconds),
        }
    }
}

trait SubsecMicros {
    fn and_utc_micros(&self) -> u32;
}

impl SubsecMicros for NaiveTime {
    fn and_utc_micros(&self) -> u32 {
        use chrono::Timelike;
        self.nanosecond() / 1000
    }
}

/// Python's `repr()` of a float: the shortest digits that read back the same, in fixed notation for exponents from -4
/// to 15 and in scientific notation (`1e+16`) otherwise.
pub fn python_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.to_owned();
    }
    // `{:e}` gives the shortest round-trip digits: `-1.2345e3`.
    let sci = format!("{x:e}");
    let (mantissa, exponent) = sci.split_once('e').expect("an exponent");
    let exponent: i32 = exponent.parse().expect("an integer exponent");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if negative { "-" } else { "" };
    if (-4..16).contains(&exponent) {
        let point = exponent + 1; // digits before the decimal point
        let text = if point <= 0 {
            format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
        } else if point as usize >= digits.len() {
            format!("{digits}{}.0", "0".repeat(point as usize - digits.len()))
        } else {
            format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
        };
        format!("{sign}{text}")
    } else {
        let rest = &digits[1..];
        let mantissa = if rest.is_empty() { digits[..1].to_owned() } else { format!("{}.{rest}", &digits[..1]) };
        let exp_sign = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{mantissa}e{exp_sign}{:02}", exponent.unsigned_abs())
    }
}

/// Python's `str()` of a `timedelta` of `seconds`, to the microsecond.
fn python_timedelta_str(seconds: f64) -> String {
    let micros_total = (seconds * 1e6).round() as i64;
    let days = micros_total.div_euclid(86_400_000_000);
    let rest = micros_total.rem_euclid(86_400_000_000);
    let (h, m, s, us) = (rest / 3_600_000_000, rest / 60_000_000 % 60, rest / 1_000_000 % 60, rest % 1_000_000);
    let clock = if us == 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{h}:{m:02}:{s:02}.{us:06}") };
    match days {
        0 => clock,
        1 | -1 => format!("{days} day, {clock}"),
        _ => format!("{days} days, {clock}"),
    }
}

/// Why a workbook couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum XlsxError {
    #[error("the file couldn't be opened as an .xlsx workbook")]
    NotAWorkbook,
    #[error("a sheet of the workbook couldn't be read")]
    Unreadable,
}

/// A sheet's rows, the first being row 1; a row's cells, the first being column A.
pub type Rows = Vec<Vec<Value>>;

/// A parsed XML element: its local name, attributes by local name, children and the text directly inside it.
#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Every descendant named `name`, in document order.
    fn descendants<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.descendants(name, out);
        }
    }
}

fn local(name: &str) -> String {
    match name.rsplit_once(':') {
        Some((_, local)) => local.to_owned(),
        None => name.to_owned(),
    }
}

fn entity(name: &str) -> Option<char> {
    match name {
        "lt" => Some('<'),
        "gt" => Some('>'),
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

/// Parses an XML document into its root element.
fn parse_xml(bytes: &[u8]) -> Result<Node, ()> {
    let text = std::str::from_utf8(bytes).map_err(|_| ())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Node> = vec![Node::default()];
    loop {
        match reader.read_event().map_err(|_| ())? {
            Event::Start(e) => {
                let node = element(&e)?;
                stack.push(node);
            }
            Event::Empty(e) => {
                let node = element(&e)?;
                stack.last_mut().ok_or(())?.children.push(node);
            }
            Event::End(_) => {
                let node = stack.pop().ok_or(())?;
                stack.last_mut().ok_or(())?.children.push(node);
            }
            Event::Text(t) => stack.last_mut().ok_or(())?.text.push_str(&t.xml10_content()),
            Event::CData(t) => stack.last_mut().ok_or(())?.text.push_str(&t),
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref().map_err(|_| ())? {
                    Some(c) => c,
                    None => entity(&r).ok_or(())?,
                };
                stack.last_mut().ok_or(())?.text.push(c);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut document = stack.pop().ok_or(())?;
    if !stack.is_empty() || document.children.len() != 1 {
        return Err(());
    }
    Ok(document.children.remove(0))
}

fn element(e: &quick_xml::events::BytesStart<'_>) -> Result<Node, ()> {
    let mut attrs = Vec::new();
    for attr in e.attributes() {
        let attr = attr.map_err(|_| ())?;
        let value = attr.normalized_value(XmlVersion::Implicit1_0).map_err(|_| ())?;
        attrs.push((local(attr.key.as_ref()), value.into_owned()));
    }
    Ok(Node { name: local(e.name().as_ref()), attrs, children: Vec::new(), text: String::new() })
}

/// The zip archive, read part by part.
struct Package {
    zip: zip::ZipArchive<Cursor<Vec<u8>>>,
}

impl Package {
    fn part(&mut self, name: &str) -> Option<Result<Vec<u8>, ()>> {
        let file = match self.zip.by_name(name) {
            Ok(file) => file,
            Err(zip::result::ZipError::FileNotFound) => return None,
            Err(_) => return Some(Err(())),
        };
        let mut bytes = Vec::new();
        let read = file.take(MAX_PART_BYTES + 1).read_to_end(&mut bytes);
        Some(match read {
            Ok(n) if (n as u64) <= MAX_PART_BYTES => Ok(bytes),
            _ => Err(()),
        })
    }

    fn xml(&mut self, name: &str) -> Option<Result<Node, ()>> {
        self.part(name).map(|bytes| bytes.and_then(|b| parse_xml(&b)))
    }
}

/// Resolves a relationship target against the folder of the part that holds the relationships.
fn resolve(base_dir: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_owned();
    }
    let mut parts: Vec<&str> = base_dir.split('/').filter(|p| !p.is_empty()).collect();
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(piece),
        }
    }
    parts.join("/")
}

const WORKBOOK_TYPES: &[&str] = &[
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
    "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
    "application/vnd.ms-excel.template.macroEnabled.main+xml",
    "application/vnd.ms-excel.addin.macroEnabled.main+xml",
];

/// openpyxl's built-in number formats.
fn builtin_format(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => "\"$\"#,##0_);(\"$\"#,##0)",
        6 => "\"$\"#,##0_);[Red](\"$\"#,##0)",
        7 => "\"$\"#,##0.00_);(\"$\"#,##0.00)",
        8 => "\"$\"#,##0.00_);[Red](\"$\"#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0_);(#,##0)",
        38 => "#,##0_);[Red](#,##0)",
        39 => "#,##0.00_);(#,##0.00)",
        40 => "#,##0.00_);[Red](#,##0.00)",
        41 => r#"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"#,
        42 => r#"_("$"* #,##0_);_("$"* \(#,##0\);_("$"* "-"_);_(@_)"#,
        43 => r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#,
        44 => r#"_("$"* #,##0.00_)_("$"* \(#,##0.00\)_("$"* "-"??_)_(@_)"#,
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// openpyxl's `is_date_format`: the first section, without quoted literals and bracketed locale or colour codes (but
/// keeping `[h]`, `[mm]`, `[s]` and the like), has a `d`, `m`, `h`, `y` or `s` not escaped by `_` or `\`.
pub fn is_date_format(fmt: &str) -> bool {
    let first = fmt.split(';').next().unwrap_or("");
    let chars: Vec<char> = first.chars().collect();
    let mut kept = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"'
            && let Some(end) = chars[i + 1..].iter().position(|&x| x == '"')
        {
            i += end + 2;
            continue;
        }
        if c == '['
            && !elapsed_bracket(&chars[i + 1..])
            && let Some(end) = chars[i + 1..].iter().position(|&x| x == ']')
        {
            i += end + 2;
            continue;
        }
        kept.push(c);
        i += 1;
    }
    kept.iter().enumerate().any(|(i, c)| "dmhysDMHYS".contains(*c) && (i == 0 || !matches!(kept[i - 1], '_' | '\\')))
}

/// Whether the text after a `[` starts with `h]`, `hh]`, `m]`, `mm]`, `s]` or `ss]` (openpyxl's lookahead).
fn elapsed_bracket(rest: &[char]) -> bool {
    for unit in ['h', 'm', 's'] {
        if rest.first() == Some(&unit)
            && (rest.get(1) == Some(&']') || (rest.get(1) == Some(&unit) && rest.get(2) == Some(&']')))
        {
            return true;
        }
    }
    false
}

/// openpyxl's `is_timedelta_format`: the first section has `[h]`, `[hh]`, `[m]`, `[mm]`, `[s]` or `[ss]`, in any
/// case.
pub fn is_timedelta_format(fmt: &str) -> bool {
    let first = fmt.split(';').next().unwrap_or("").to_lowercase();
    ["[h]", "[hh]", "[m]", "[mm]", "[s]", "[ss]"].iter().any(|t| first.contains(t))
}

/// Which cell styles (indexes into `cellXfs`) hold dates, and which of those elapsed times.
#[derive(Debug, Default)]
struct Styles {
    dates: Vec<bool>,
    durations: Vec<bool>,
}

impl Styles {
    fn read(root: &Node) -> Styles {
        let mut custom: HashMap<u32, String> = HashMap::new();
        if let Some(formats) = root.child("numFmts") {
            for f in formats.all("numFmt") {
                if let (Some(id), Some(code)) = (f.attr("numFmtId").and_then(|v| v.parse().ok()), f.attr("formatCode"))
                {
                    custom.insert(id, code.to_owned());
                }
            }
        }
        let mut styles = Styles::default();
        if let Some(xfs) = root.child("cellXfs") {
            for xf in xfs.all("xf") {
                let id: u32 = xf.attr("numFmtId").and_then(|v| v.parse().ok()).unwrap_or(0);
                let fmt = custom.get(&id).map(String::as_str).or_else(|| builtin_format(id));
                styles.dates.push(fmt.is_some_and(is_date_format));
                styles.durations.push(fmt.is_some_and(is_timedelta_format));
            }
        }
        styles
    }
}

/// An opened workbook: its sheets by title, in order, and what reading their cells needs.
pub struct Workbook {
    package: Package,
    /// Each sheet's title and its part's path.
    sheets: Vec<(String, String)>,
    shared: Vec<String>,
    styles: Styles,
    date1904: bool,
}

impl Workbook {
    /// Opens the workbook in `data`, reading everything but the sheets themselves.
    pub fn open(data: &[u8]) -> Result<Workbook, XlsxError> {
        let bad = |_| XlsxError::NotAWorkbook;
        let zip = zip::ZipArchive::new(Cursor::new(data.to_vec())).map_err(|_| XlsxError::NotAWorkbook)?;
        let mut package = Package { zip };
        let types = package.xml("[Content_Types].xml").ok_or(XlsxError::NotAWorkbook)?.map_err(bad)?;
        let workbook_path = types
            .all("Override")
            .find(|o| o.attr("ContentType").is_some_and(|t| WORKBOOK_TYPES.contains(&t)))
            .and_then(|o| o.attr("PartName"))
            .map(|p| p.trim_start_matches('/').to_owned())
            .ok_or(XlsxError::NotAWorkbook)?;
        let workbook = package.xml(&workbook_path).ok_or(XlsxError::NotAWorkbook)?.map_err(bad)?;
        let (dir, file) = workbook_path.rsplit_once('/').unwrap_or(("", workbook_path.as_str()));
        let rels_path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let rels = match package.xml(&rels_path) {
            Some(rels) => rels.map_err(bad)?,
            None => Node::default(),
        };
        let mut targets: HashMap<String, (String, String)> = HashMap::new();
        for rel in rels.all("Relationship") {
            if let (Some(id), Some(kind), Some(target)) = (rel.attr("Id"), rel.attr("Type"), rel.attr("Target")) {
                targets.insert(id.to_owned(), (kind.to_owned(), resolve(dir, target)));
            }
        }
        let of_kind =
            |suffix: &str| targets.values().find(|(kind, _)| kind.ends_with(suffix)).map(|(_, path)| path.clone());

        let shared = match of_kind("/sharedStrings").and_then(|p| package.xml(&p)) {
            Some(table) => {
                let table = table.map_err(bad)?;
                let mut items = Vec::new();
                table.descendants("si", &mut items);
                items.into_iter().map(|si| text_content(si).replace("x005F_", "")).collect()
            }
            None => Vec::new(),
        };
        let styles = match of_kind("/styles").and_then(|p| package.xml(&p)) {
            Some(styles) => Styles::read(&styles.map_err(bad)?),
            None => Styles::default(),
        };
        let date1904 = workbook
            .child("workbookPr")
            .and_then(|p| p.attr("date1904"))
            .is_some_and(|v| matches!(v.trim(), "1" | "true"));

        let mut sheets = Vec::new();
        if let Some(list) = workbook.child("sheets") {
            for sheet in list.all("sheet") {
                let (Some(title), Some(id)) = (sheet.attr("name"), sheet.attr("id")) else {
                    return Err(XlsxError::NotAWorkbook);
                };
                let (kind, path) = targets.get(id).ok_or(XlsxError::NotAWorkbook)?;
                if kind.ends_with("/worksheet") {
                    sheets.push((title.to_owned(), path.clone()));
                }
            }
        }
        Ok(Workbook { package, sheets, shared, styles, date1904 })
    }

    /// The sheets' titles, in workbook order.
    pub fn titles(&self) -> Vec<String> {
        self.sheets.iter().map(|(t, _)| t.clone()).collect()
    }

    /// The rows of the `index`th sheet.
    pub fn rows(&mut self, index: usize) -> Result<Rows, XlsxError> {
        let path = self.sheets[index].1.clone();
        let sheet = self.package.xml(&path).ok_or(XlsxError::Unreadable)?.map_err(|_| XlsxError::Unreadable)?;
        let (max_col, max_row) = sheet
            .child("dimension")
            .and_then(|d| d.attr("ref"))
            .and_then(dimension)
            .map_or((None, None), |(c, r)| (Some(c), Some(r)));
        let Some(data) = sheet.child("sheetData") else { return Ok(Vec::new()) };
        let mut rows: Rows = Vec::new();
        let mut row_counter = 0usize;
        for row in data.all("row") {
            row_counter = match row.attr("r") {
                Some(r) => row_number(r).ok_or(XlsxError::Unreadable)?,
                None => row_counter + 1,
            };
            let mut col_counter = 0usize;
            let mut cells: Vec<(usize, Value)> = Vec::new();
            for cell in row.all("c") {
                col_counter = match cell.attr("r") {
                    Some(r) => coordinate(r).ok_or(XlsxError::Unreadable)?.0,
                    None => col_counter + 1,
                };
                cells.push((col_counter, self.value(cell)?));
            }
            if max_row.is_some_and(|m| row_counter > m) {
                break;
            }
            if row_counter < rows.len() + 1 {
                continue; // a row already passed: openpyxl skips it
            }
            while rows.len() + 1 < row_counter {
                rows.push(Vec::new());
            }
            let width = max_col.or_else(|| cells.last().map(|(c, _)| *c)).unwrap_or(0);
            let mut values = vec![Value::Empty; width];
            for (column, value) in cells {
                if (1..=width).contains(&column) {
                    values[column - 1] = value;
                }
            }
            rows.push(values);
        }
        Ok(rows)
    }

    fn value(&self, cell: &Node) -> Result<Value, XlsxError> {
        let kind = cell.attr("t").unwrap_or("n");
        let style: usize = match cell.attr("s") {
            Some(s) if !s.is_empty() => s.parse().map_err(|_| XlsxError::Unreadable)?,
            _ => 0,
        };
        if kind == "inlineStr" {
            return Ok(match cell.child("is") {
                Some(is) => Value::Text(text_content(is)),
                None => Value::Empty,
            });
        }
        let raw = cell.child("v").map(|v| v.text.as_str()).unwrap_or("");
        if raw.is_empty() {
            return Ok(Value::Empty);
        }
        Ok(match kind {
            "n" => {
                let number = cast_number(raw).ok_or(XlsxError::Unreadable)?;
                if self.styles.dates.get(style).copied().unwrap_or(false) {
                    let duration = self.styles.durations.get(style).copied().unwrap_or(false);
                    from_excel(number, self.date1904, duration).unwrap_or(Value::Text("#VALUE!".to_owned()))
                } else {
                    number
                }
            }
            "s" => {
                let i: usize = raw.trim().parse().map_err(|_| XlsxError::Unreadable)?;
                Value::Text(self.shared.get(i).cloned().ok_or(XlsxError::Unreadable)?)
            }
            "b" => Value::Bool(raw.trim().parse::<i64>().map_err(|_| XlsxError::Unreadable)? != 0),
            "d" => from_iso8601(raw).ok_or(XlsxError::Unreadable)?,
            _ => Value::Text(raw.to_owned()), // "str", "e" and anything else: the text as written
        })
    }
}

/// A `<si>` or `<is>` element's text: its `<t>`, then each run's `<t>`.
fn text_content(node: &Node) -> String {
    let mut out = String::new();
    if let Some(t) = node.child("t") {
        out.push_str(&t.text);
    }
    for run in node.all("r") {
        if let Some(t) = run.child("t") {
            out.push_str(&t.text);
        }
    }
    out
}

/// openpyxl's `_cast_number`: a float when the text has `.`, `E` or `e`, else an integer.
fn cast_number(raw: &str) -> Option<Value> {
    if raw.contains(['.', 'E', 'e']) { python_float(raw).map(Value::Float) } else { python_int(raw).map(Value::Int) }
}

/// Python's `int()` of a text: optional spaces and sign, digits (`_` between them allowed).
fn python_int(raw: &str) -> Option<i64> {
    let t = raw.trim();
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.is_empty() || !underscores_between_digits(digits) {
        return None;
    }
    t.replace('_', "").parse().ok()
}

/// Whether every `_` in `text` sits between two digits, as Python's `int()` and `float()` need.
fn underscores_between_digits(text: &str) -> bool {
    let b = text.as_bytes();
    b.iter().enumerate().all(|(i, &c)| {
        c != b'_' || (i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit())
    })
}

/// Python's `float()` of a text: surrounding whitespace, `_` between digits, `inf`, `infinity` and `nan` in any case.
pub fn python_float(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() || !underscores_between_digits(t) {
        return None;
    }
    let t = t.replace('_', "");
    let body = t.strip_prefix(['+', '-']).unwrap_or(&t).to_ascii_lowercase();
    if matches!(body.as_str(), "inf" | "infinity" | "nan") {
        return t.to_ascii_lowercase().parse().ok();
    }
    // Rust also reads "infinity" spellings Python doesn't (none) and refuses forms Python refuses ("1e", "e5").
    if !body.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-')) {
        return None;
    }
    t.parse().ok()
}

/// openpyxl's `from_excel`: Excel serial days to a date and time, a time of day below 1, or a duration.
fn from_excel(number: Value, date1904: bool, duration: bool) -> Option<Value> {
    let value = match number {
        Value::Int(n) => n as f64,
        Value::Float(x) => x,
        _ => return None,
    };
    if !value.is_finite() {
        return None;
    }
    if duration {
        let seconds = value * 86_400.0;
        let micros = (seconds * 1e6).round();
        // Rounded to the millisecond, as openpyxl does.
        return Some(Value::Duration(((micros / 1000.0).round() * 1000.0) / 1e6));
    }
    let mut day = value.floor();
    let fraction = value - day;
    let millis = python_round(fraction * 86_400.0 * 1000.0) as i64;
    let diff = TimeDelta::try_milliseconds(millis)?;
    if (0.0..1.0).contains(&value) && diff.num_days() == 0 {
        let time = NaiveTime::MIN + diff;
        return Some(Value::Time(time));
    }
    let epoch = if date1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)?
    } else {
        if 0.0 < value && value < 60.0 {
            day += 1.0;
        }
        NaiveDate::from_ymd_opt(1899, 12, 30)?
    };
    if day.abs() > 1e8 {
        return None;
    }
    let start = epoch.and_hms_opt(0, 0, 0)?.checked_add_signed(TimeDelta::try_days(day as i64)?)?;
    let moment = start.checked_add_signed(diff)?;
    // Python's datetime stops at year 1 and 9999.
    let year = chrono::Datelike::year(&moment);
    (1..=9999).contains(&year).then_some(Value::DateTime(moment))
}

/// Python's `round()` of a float to an integer: ties to even.
fn python_round(x: f64) -> f64 {
    x.round_ties_even()
}

/// openpyxl's `from_ISO8601` for `t="d"` cells: a date, a date and time, or a time.
fn from_iso8601(raw: &str) -> Option<Value> {
    let t = raw.trim();
    let t = t.strip_suffix('Z').unwrap_or(t);
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return Some(Value::Date(d));
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(t, fmt) {
            return Some(Value::DateTime(dt));
        }
    }
    for fmt in ["%H:%M:%S%.f", "%H:%M"] {
        if let Ok(time) = NaiveTime::parse_from_str(t, fmt) {
            return Some(Value::Time(time));
        }
    }
    None
}

/// A cell reference (`B12`): its column and row, from 1.
fn coordinate(r: &str) -> Option<(usize, usize)> {
    let r = r.trim().replace('$', "");
    let split = r.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = r.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let column = letters.to_ascii_uppercase().bytes().fold(0usize, |n, b| n * 26 + usize::from(b - b'A' + 1));
    Some((column, digits.parse().ok()?))
}

/// A row's `r`: an integer, or a float with no fraction.
fn row_number(r: &str) -> Option<usize> {
    if let Ok(n) = r.trim().parse::<usize>() {
        return Some(n);
    }
    let x: f64 = r.trim().parse().ok()?;
    (x.fract() == 0.0 && x >= 0.0).then_some(x as usize)
}

/// A `<dimension ref>`: its last column and row (`A1:I7` gives 9 and 7; `A1` gives 1 and 1).
fn dimension(r: &str) -> Option<(usize, usize)> {
    let last = r.rsplit(':').next()?;
    coordinate(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_print_as_python_repr() {
        for (x, text) in [
            (5.0, "5.0"),
            (0.1, "0.1"),
            (2640.5, "2640.5"),
            (1e16, "1e+16"),
            (1.5e-7, "1.5e-07"),
            (0.0001, "0.0001"),
            (-12.25, "-12.25"),
            (123456789012345.0, "123456789012345.0"),
        ] {
            assert_eq!(python_float_repr(x), text);
        }
    }

    #[test]
    fn date_formats_as_openpyxl_tells_them() {
        assert!(is_date_format("mm-dd-yy"));
        assert!(is_date_format("[$-409]d-mmm-yy"));
        assert!(is_date_format("[h]:mm:ss"));
        assert!(!is_date_format("0.00"));
        assert!(!is_date_format("\"$\"#,##0_);(\"$\"#,##0)"));
        assert!(!is_date_format("[Red]0.00"));
        assert!(!is_date_format("General"));
        assert!(is_timedelta_format("[h]:mm"));
        assert!(!is_timedelta_format("h:mm"));
    }

    #[test]
    fn serial_days_read_as_openpyxl_reads_them() {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap();
        assert_eq!(from_excel(Value::Int(47973), false, false), Some(Value::DateTime(date(2031, 5, 5))));
        assert_eq!(from_excel(Value::Int(1), false, false), Some(Value::DateTime(date(1900, 1, 1))));
        assert_eq!(from_excel(Value::Int(61), false, false), Some(Value::DateTime(date(1900, 3, 1))));
        assert_eq!(from_excel(Value::Int(1), true, false), Some(Value::DateTime(date(1904, 1, 2))));
        assert_eq!(from_excel(Value::Int(0), true, false), Some(Value::Time(NaiveTime::MIN)));
        assert_eq!(
            from_excel(Value::Float(0.5), false, false),
            Some(Value::Time(NaiveTime::from_hms_opt(12, 0, 0).unwrap()))
        );
    }

    #[test]
    fn python_numbers() {
        assert_eq!(python_float(" 80.25 "), Some(80.25));
        assert_eq!(python_float("1_000.5"), Some(1000.5));
        assert_eq!(python_float("1__0"), None);
        assert_eq!(python_float("n/a"), None);
        assert!(python_float("-Infinity").is_some_and(|x| x.is_infinite()));
        assert_eq!(python_int("+12"), Some(12));
        assert_eq!(python_int("12a"), None);
    }

    #[test]
    fn coordinates() {
        assert_eq!(coordinate("B12"), Some((2, 12)));
        assert_eq!(coordinate("AA1"), Some((27, 1)));
        assert_eq!(dimension("A1:I7"), Some((9, 7)));
        assert_eq!(dimension("A1"), Some((1, 1)));
    }
}
