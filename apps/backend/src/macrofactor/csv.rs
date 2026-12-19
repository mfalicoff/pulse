//! Reading a CSV as tri-planner does: `csv.Sniffer().sniff(text[:4096], delimiters=",;\t")`, falling back to
//! `csv.excel` when it can't tell, then `csv.reader` over the text's lines. Both are ported from CPython (`csv.py` and
//! `_csv.c`) for what the import uses: the delimiter among `,`, `;` and tab, the quote character (`"` or `'`),
//! doubled quotes and spaces after a delimiter, non-strict parsing.

/// The dialect the sniffer finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dialect {
    pub delimiter: char,
    pub quotechar: char,
    pub doublequote: bool,
    pub skipinitialspace: bool,
}

/// `csv.excel`: commas, `"` quotes, doubled quotes.
pub const EXCEL: Dialect = Dialect { delimiter: ',', quotechar: '"', doublequote: true, skipinitialspace: false };

/// A line with a carriage return in the middle of an unquoted field: CPython's reader refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewlineInField;

const DELIMITERS: [char; 3] = [',', ';', '\t'];
const PREFERRED: [char; 5] = [',', '\t', ';', ' ', ':'];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A character the quote regexes accept as a delimiter: `[^\w\n"']`.
fn delim_class(c: char) -> bool {
    !is_word(c) && c != '\n' && c != '"' && c != '\''
}

/// `csv.Sniffer().sniff(sample, delimiters=",;\t")`, or `None` where Python raises "Could not determine delimiter".
pub fn sniff(sample: &str) -> Option<Dialect> {
    let chars: Vec<char> = sample.chars().collect();
    let (quotechar, doublequote, mut delimiter, mut skipinitialspace) = guess_quote_and_delimiter(&chars);
    if delimiter.is_none() {
        let (d, skip) = guess_delimiter(sample)?;
        delimiter = Some(d);
        skipinitialspace = skip;
    }
    Some(Dialect { delimiter: delimiter?, quotechar: quotechar.unwrap_or('"'), doublequote, skipinitialspace })
}

/// One match of the quote regexes: the quote, the delimiter (if the pattern has one) and whether a space followed it.
struct QuoteMatch {
    quote: char,
    delim: Option<char>,
    space: bool,
}

/// `Sniffer._guess_quote_and_delimiter`: looks for quoted fields next to a delimiter, trying four patterns in turn
/// (`,".*?",`, then `^".*?",`, then `,".*?"$`, then `^".*?"$`, multiline, `.` matching newlines).
fn guess_quote_and_delimiter(s: &[char]) -> (Option<char>, bool, Option<char>, bool) {
    let mut matches = Vec::new();
    for pattern in 0..4 {
        matches = find_all(s, pattern);
        if !matches.is_empty() {
            break;
        }
    }
    if matches.is_empty() {
        return (None, false, None, false);
    }
    let mut quotes: Vec<(char, usize)> = Vec::new();
    let mut delims: Vec<(char, usize)> = Vec::new();
    let mut spaces = 0;
    for m in &matches {
        bump(&mut quotes, m.quote);
        if let Some(d) = m.delim
            && DELIMITERS.contains(&d)
        {
            bump(&mut delims, d);
        }
        if m.space {
            spaces += 1;
        }
    }
    let quotechar = most(&quotes).expect("a quote");
    let (delim, skipinitialspace) = match most(&delims) {
        Some(d) => (Some(d), delims.iter().find(|(c, _)| *c == d).map(|(_, n)| *n) == Some(spaces)),
        None => (None, false),
    };
    // A doubled quote inside a quoted field: `((delim)|^)\W*quote[^delim\n]*quote[^delim\n]*quote\W*((delim)|$)`.
    let doublequote = has_doubled_quote(s, quotechar, delim);
    (Some(quotechar), doublequote, delim, skipinitialspace)
}

fn bump(counts: &mut Vec<(char, usize)>, c: char) {
    match counts.iter_mut().find(|(k, _)| *k == c) {
        Some((_, n)) => *n += 1,
        None => counts.push((c, 1)),
    }
}

/// Python's `max(d, key=d.get)`: the first key seen among those with the highest count.
fn most(counts: &[(char, usize)]) -> Option<char> {
    let mut best: Option<(char, usize)> = None;
    for &(c, n) in counts {
        if best.is_none_or(|(_, b)| n > b) {
            best = Some((c, n));
        }
    }
    best.map(|(c, _)| c)
}

fn line_start(s: &[char], i: usize) -> bool {
    i == 0 || s[i - 1] == '\n'
}

fn line_end(s: &[char], i: usize) -> bool {
    i == s.len() || s[i] == '\n'
}

/// `re.findall` of one quote pattern: non-overlapping matches, left to right.
fn find_all(s: &[char], pattern: usize) -> Vec<QuoteMatch> {
    let mut out = Vec::new();
    let mut i = 0;
    while i <= s.len() {
        match match_at(s, i, pattern) {
            Some((end, m)) => {
                out.push(m);
                i = if end > i { end } else { i + 1 };
            }
            None => i += 1,
        }
    }
    out
}

/// Tries one pattern at `i`, giving where the match ends.
fn match_at(s: &[char], i: usize, pattern: usize) -> Option<(usize, QuoteMatch)> {
    match pattern {
        // (?P<delim>[^\w\n"'])(?P<space> ?)(?P<quote>["']).*?(?P=quote)(?P=delim)
        0 => {
            let d = *s.get(i)?;
            if !delim_class(d) {
                return None;
            }
            for space in [true, false] {
                let q_at = i + 1 + usize::from(space);
                if space && s.get(i + 1) != Some(&' ') {
                    continue;
                }
                let Some(&q) = s.get(q_at) else { continue };
                if q != '"' && q != '\'' {
                    continue;
                }
                for j in q_at + 1..s.len() {
                    if s[j] == q && s.get(j + 1) == Some(&d) {
                        return Some((j + 2, QuoteMatch { quote: q, delim: Some(d), space }));
                    }
                }
            }
            None
        }
        // (?:^|\n)(?P<quote>["']).*?(?P=quote)(?P<delim>[^\w\n"'])(?P<space> ?)
        1 => {
            let start = start_of_line(s, i)?;
            let q = *s.get(start)?;
            if q != '"' && q != '\'' {
                return None;
            }
            let mut j = start + 1;
            while j < s.len() {
                if s[j] == q
                    && let Some(&d) = s.get(j + 1)
                    && delim_class(d)
                {
                    let space = s.get(j + 2) == Some(&' ');
                    let end = j + 2 + usize::from(space);
                    return Some((end, QuoteMatch { quote: q, delim: Some(d), space }));
                }
                j += 1;
            }
            None
        }
        // (?P<delim>[^\w\n"'])(?P<space> ?)(?P<quote>["']).*?(?P=quote)(?:$|\n)
        2 => {
            let d = *s.get(i)?;
            if !delim_class(d) {
                return None;
            }
            for space in [true, false] {
                if space && s.get(i + 1) != Some(&' ') {
                    continue;
                }
                let q_at = i + 1 + usize::from(space);
                let Some(&q) = s.get(q_at) else { continue };
                if q != '"' && q != '\'' {
                    continue;
                }
                let mut j = q_at + 1;
                while j < s.len() {
                    if s[j] == q && line_end(s, j + 1) {
                        let end = j + 1; // `$` matches first, before the newline
                        return Some((end, QuoteMatch { quote: q, delim: Some(d), space }));
                    }
                    j += 1;
                }
            }
            None
        }
        // (?:^|\n)(?P<quote>["']).*?(?P=quote)(?:$|\n)
        _ => {
            let start = start_of_line(s, i)?;
            let q = *s.get(start)?;
            if q != '"' && q != '\'' {
                return None;
            }
            let mut j = start + 1;
            while j < s.len() {
                if s[j] == q && line_end(s, j + 1) {
                    let end = if j + 1 < s.len() { j + 2 } else { j + 1 };
                    return Some((end, QuoteMatch { quote: q, delim: None, space: false }));
                }
                j += 1;
            }
            None
        }
    }
}

/// `(?:^|\n)` at `i`: where the text after it starts (`i` at a line start, or after a `\n` at `i`).
fn start_of_line(s: &[char], i: usize) -> Option<usize> {
    if s.get(i) == Some(&'\n') {
        Some(i + 1)
    } else if line_start(s, i) {
        Some(i)
    } else {
        None
    }
}

/// The sniffer's doubled-quote check, `((delim)|^)\W*quote[^delim\n]*quote[^delim\n]*quote\W*((delim)|$)` (multiline),
/// with `delim` empty when no delimiter was found (then any line with three quotes matches).
fn has_doubled_quote(s: &[char], q: char, d: Option<char>) -> bool {
    let Some(d) = d else {
        return s.split(|&c| c == '\n').any(|line| line.iter().filter(|&&c| c == q).count() >= 3);
    };
    let non_word = |c: char| !is_word(c);
    let field = |c: char| c != d && c != '\n';
    // Positions after a quote reached through `[^delim\n]*` from `from`.
    let quotes_after = |from: usize| -> Vec<usize> {
        let mut out = Vec::new();
        let mut x = from;
        while x < s.len() {
            if s[x] == q {
                out.push(x);
            }
            if !field(s[x]) {
                break;
            }
            x += 1;
        }
        out
    };
    let tail_ends = |from: usize| -> bool {
        let mut e = from;
        loop {
            if s.get(e) == Some(&d) || line_end(s, e) {
                return true;
            }
            if e < s.len() && non_word(s[e]) {
                e += 1;
            } else {
                return false;
            }
        }
    };
    for start in 0..=s.len() {
        let begin = if s.get(start) == Some(&d) {
            start + 1
        } else if line_start(s, start) {
            start
        } else {
            continue;
        };
        let mut a = begin;
        loop {
            if s.get(a) == Some(&q) {
                for b in quotes_after(a + 1) {
                    for c in quotes_after(b + 1) {
                        if tail_ends(c + 1) {
                            return true;
                        }
                    }
                }
            }
            if a < s.len() && non_word(s[a]) {
                a += 1;
            } else {
                break;
            }
        }
    }
    false
}

/// `Sniffer._guess_delimiter`: the character among the allowed ones that appears the same number of times on
/// (almost) every line, looking at 10 more lines each round.
fn guess_delimiter(sample: &str) -> Option<(char, bool)> {
    let data: Vec<&str> = sample.split('\n').filter(|l| !l.is_empty()).collect();
    if data.is_empty() {
        return None;
    }
    // Only these characters can be chosen, so only they are counted.
    let ascii: Vec<char> = DELIMITERS.to_vec();
    let chunk = data.len().min(10);
    let mut iteration = 0;
    let mut frequencies: Vec<Vec<(usize, usize)>> = vec![Vec::new(); ascii.len()];
    let mut start = 0;
    let mut end = chunk;
    let mut delims: Vec<(char, (usize, i64))> = Vec::new();
    while start < data.len() {
        iteration += 1;
        for line in &data[start..end.min(data.len())] {
            for (k, ch) in ascii.iter().enumerate() {
                let freq = line.matches(*ch).count();
                let table = &mut frequencies[k];
                match table.iter_mut().find(|(f, _)| *f == freq) {
                    Some((_, n)) => *n += 1,
                    None => table.push((freq, 1)),
                }
            }
        }
        let mut modes: Vec<(char, (usize, i64))> = Vec::new();
        for (k, ch) in ascii.iter().enumerate() {
            let items = &frequencies[k];
            if items.len() == 1 && items[0].0 == 0 {
                continue;
            }
            if items.is_empty() {
                continue;
            }
            // max by count, the first of equals
            let mut best = 0;
            for (i, item) in items.iter().enumerate() {
                if item.1 > items[best].1 {
                    best = i;
                }
            }
            let others: usize = items.iter().enumerate().filter(|(i, _)| *i != best).map(|(_, x)| x.1).sum();
            modes.push((*ch, (items[best].0, items[best].1 as i64 - others as i64)));
        }
        let total = (chunk * iteration).min(data.len()) as f64;
        // `delims` carries over from the rounds before, as in CPython.
        let mut consistency = 1.0f64;
        let threshold = 0.9;
        while delims.is_empty() && consistency >= threshold {
            for (ch, v) in &modes {
                if v.0 > 0 && v.1 > 0 && (v.1 as f64 / total) >= consistency {
                    delims.push((*ch, *v));
                }
            }
            consistency -= 0.01;
        }
        if delims.len() == 1 {
            let d = delims[0].0;
            return Some((d, skip_initial_space(data[0], d)));
        }
        start = end;
        end += chunk;
    }
    if delims.is_empty() {
        return None;
    }
    for d in PREFERRED {
        if delims.iter().any(|(c, _)| *c == d) {
            return Some((d, skip_initial_space(data[0], d)));
        }
    }
    let best = delims.iter().max_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)))?;
    Some((best.0, skip_initial_space(data[0], best.0)))
}

fn skip_initial_space(line: &str, d: char) -> bool {
    line.matches(d).count() == line.matches(&format!("{d} ")).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    StartRecord,
    StartField,
    InField,
    InQuotedField,
    QuoteInQuotedField,
    EatCrnl,
}

/// `list(csv.reader(io.StringIO(text), dialect))`, non-strict: every record, an empty line as an empty record.
pub fn read(text: &str, dialect: Dialect) -> Result<Vec<Vec<String>>, NewlineInField> {
    let mut records = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut field_len = 0usize; // chars in `field`, as `_csv.c` counts them
    let mut state = State::StartRecord;

    // Each character of a line, then the end of the line (`None`).
    for line in text.split_inclusive('\n') {
        for c in line.chars().map(Some).chain(std::iter::once(None)) {
            let mut again = true;
            while again {
                again = false;
                let newline = matches!(c, Some('\n' | '\r'));
                // The character, in the branches where there is one (`c` is `None` only at the end of a line).
                let ch = c.unwrap_or_default();
                match state {
                    State::StartRecord => {
                        if c.is_none() {
                            // an empty line: an empty record
                        } else if newline {
                            state = State::EatCrnl;
                        } else {
                            state = State::StartField;
                            again = true;
                        }
                    }
                    State::StartField => {
                        if newline || c.is_none() {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                            state = if c.is_none() { State::StartRecord } else { State::EatCrnl };
                        } else if c == Some(dialect.quotechar) {
                            state = State::InQuotedField;
                        } else if c == Some(' ') && dialect.skipinitialspace {
                        } else if c == Some(dialect.delimiter) {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                        } else {
                            field.push(ch);
                            field_len += 1;
                            state = State::InField;
                        }
                    }
                    State::InField => {
                        if newline || c.is_none() {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                            state = if c.is_none() { State::StartRecord } else { State::EatCrnl };
                        } else if c == Some(dialect.delimiter) {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                            state = State::StartField;
                        } else {
                            field.push(ch);
                            field_len += 1;
                        }
                    }
                    State::InQuotedField => {
                        if c.is_none() {
                        } else if c == Some(dialect.quotechar) {
                            state = if dialect.doublequote { State::QuoteInQuotedField } else { State::InField };
                        } else {
                            field.push(ch);
                            field_len += 1;
                        }
                    }
                    State::QuoteInQuotedField => {
                        if c == Some(dialect.quotechar) {
                            field.push(dialect.quotechar);
                            field_len += 1;
                            state = State::InQuotedField;
                        } else if c == Some(dialect.delimiter) {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                            state = State::StartField;
                        } else if newline || c.is_none() {
                            fields.push(std::mem::take(&mut field));
                            field_len = 0;
                            state = if c.is_none() { State::StartRecord } else { State::EatCrnl };
                        } else {
                            field.push(ch);
                            field_len += 1;
                            state = State::InField;
                        }
                    }
                    State::EatCrnl => {
                        if newline {
                        } else if c.is_none() {
                            state = State::StartRecord;
                        } else {
                            return Err(NewlineInField);
                        }
                    }
                }
            }
            if c.is_none() && state == State::StartRecord {
                records.push(std::mem::take(&mut fields));
            }
        }
    }
    // The end of the text inside a field: non-strict, the field ends there.
    if field_len != 0 || state == State::InQuotedField {
        fields.push(field);
        records.push(fields);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Vec<String>> {
        read(text, sniff(text).unwrap_or(EXCEL)).unwrap()
    }

    #[test]
    fn delimiters_are_sniffed() {
        assert_eq!(sniff("a,b,c\n1,2,3\n").unwrap().delimiter, ',');
        assert_eq!(sniff("a;b;c\n1;2;3\n").unwrap().delimiter, ';');
        assert_eq!(sniff("a\tb\n1\t2\n").unwrap().delimiter, '\t');
        assert_eq!(sniff("date,workout,exercise\n2031-06-05,\"Pull, heavy\",Chin-Up\n").unwrap().delimiter, ',');
        assert_eq!(sniff("onecolumn\nvalue\n"), None);
    }

    #[test]
    fn records_as_python_reads_them() {
        assert_eq!(rows("a,b\r\n1,2\r\n"), vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(rows("a,b\n\n1,\"x, \"\"y\"\"\"\n"), vec![vec!["a", "b"], vec![], vec!["1", "x, \"y\""]]);
        assert_eq!(rows("a,b\n1,\"open\nstill\"\n"), vec![vec!["a", "b"], vec!["1", "open\nstill"]]);
        assert_eq!(rows("a,b\n1,2"), vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(read("a\rb,c\n", EXCEL), Err(NewlineInField));
    }
}
