// SPDX-License-Identifier: GPL-3.0-only

//! Lenguaje de búsqueda: texto libre y filtros como `from:bea is:unread`.
//!
//! Una consulta se lee una vez ([`parse`]) y de ahí salen las tres formas en
//! que se usa: SQL sobre lo guardado, `SEARCH` de IMAP y la búsqueda de Gmail.

use rusqlite::types::Value;

use crate::model::FolderRole;

/// Día del calendario, en la hora local del usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let date = Self { year, month, day };
        // Un día que no existe cambia al contarlo y volver.
        ((1..=12).contains(&month)
            && (1970..=9999).contains(&year)
            && Self::from_number(date.number()) == date)
            .then_some(date)
    }

    /// Días desde el 1 de enero de 1970 (algoritmo de Howard Hinnant).
    fn number(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let month = (i64::from(self.month) + 9) % 12;
        let of_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
    }

    fn from_number(number: i64) -> Self {
        let shifted = number + 719_468;
        let era = shifted.div_euclid(146_097);
        let of_era = shifted.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let real_month = if month < 10 { month + 3 } else { month - 9 };
        Self {
            year: (year + era * 400 + i64::from(real_month <= 2)) as i32,
            month: real_month as u32,
            day: (of_year - (153 * month + 2) / 5 + 1) as u32,
        }
    }

    fn minus(self, days: i64) -> Self {
        Self::from_number(self.number() - days)
    }

    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    fn imap(self) -> String {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!(
            "{}-{}-{:04}",
            self.day,
            MONTHS[self.month as usize - 1],
            self.year
        )
    }
}

/// Dónde se busca un texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Any,
    From,
    To,
    Subject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unread,
    Read,
    Starred,
    Answered,
    Draft,
}

/// Una carpeta nombrada en la consulta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// También la papelera y el correo no deseado.
    Everywhere,
    Role(FolderRole),
    Named(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    /// `exact`: entre comillas; si no, vale el principio de la palabra.
    Text {
        field: Field,
        text: String,
        exact: bool,
    },
    In(Place),
    Is(State),
    HasAttachment,
    Before(Day),
    /// Ese día o después.
    Since(Day),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    #[error("no se entiende la fecha «{0}»; prueba con 2026-01-31, ayer o 7d")]
    Date(String),
    #[error("no se entiende «{0}:{1}»")]
    Value(String, String),
}

/// Lee una consulta. `None` si no pide nada, por ejemplo mientras se escribe
/// `from:`. Los paréntesis y comillas sin cerrar se dan por cerrados.
pub fn parse(input: &str, today: Day) -> Result<Option<Expr>, QueryError> {
    let mut parser = Parser {
        tokens: tokens(input),
        at: 0,
        today,
    };
    let mut parts = Vec::new();
    while parser.at < parser.tokens.len() {
        parts.extend(parser.any()?);
        // Un paréntesis de cierre de más no estorba.
        if parser.peek() == Some(&Token::Close) {
            parser.at += 1;
        }
    }
    Ok(joined(parts, Expr::And))
}

fn joined(mut parts: Vec<Expr>, join: fn(Vec<Expr>) -> Expr) -> Option<Expr> {
    match parts.len() {
        0 | 1 => parts.pop(),
        _ => Some(join(parts)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Minus,
    Word {
        field: Option<String>,
        text: String,
        quoted: bool,
    },
}

fn tokens(input: &str) -> Vec<Token> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let quoted = |i: &mut usize| {
        *i += 1;
        let start = *i;
        while *i < chars.len() && chars[*i] != '"' {
            *i += 1;
        }
        let text: String = chars[start..*i].iter().collect();
        *i += 1;
        text
    };
    while i < chars.len() {
        match chars[i] {
            c if c.is_whitespace() => i += 1,
            '(' => {
                out.push(Token::Open);
                i += 1;
            }
            ')' => {
                out.push(Token::Close);
                i += 1;
            }
            '-' if chars.get(i + 1).is_some_and(|c| !c.is_whitespace()) => {
                out.push(Token::Minus);
                i += 1;
            }
            '"' => out.push(Token::Word {
                field: None,
                text: quoted(&mut i),
                quoted: true,
            }),
            _ => {
                let start = i;
                let mut field = None;
                while i < chars.len() && !chars[i].is_whitespace() && !"()\"".contains(chars[i]) {
                    if chars[i] == ':' && field.is_none() {
                        let name: String = chars[start..i].iter().collect();
                        if is_field(&name) {
                            field = Some(name);
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
                if field.is_none() {
                    out.push(Token::Word {
                        field,
                        text: chars[start..i].iter().collect(),
                        quoted: false,
                    });
                } else if chars.get(i) == Some(&'"') {
                    out.push(Token::Word {
                        field,
                        text: quoted(&mut i),
                        quoted: true,
                    });
                } else {
                    let start = i;
                    while i < chars.len() && !chars[i].is_whitespace() && !"()".contains(chars[i]) {
                        i += 1;
                    }
                    out.push(Token::Word {
                        field,
                        text: chars[start..i].iter().collect(),
                        quoted: false,
                    });
                }
            }
        }
    }
    out
}

const FIELDS: &[&str] = &[
    "from", "de", "to", "para", "cc", "subject", "asunto", "in", "en", "is", "es", "has", "tiene",
    "before", "antes", "after", "since", "desde",
];

fn is_field(name: &str) -> bool {
    FIELDS.iter().any(|field| field.eq_ignore_ascii_case(name))
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    today: Day,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    /// Operadores, solo en mayúsculas: en minúsculas son palabras corrientes.
    fn operator(&self, names: &[&str]) -> bool {
        matches!(self.peek(), Some(Token::Word { field: None, text, quoted: false })
            if names.contains(&text.as_str()))
    }

    fn any(&mut self) -> Result<Option<Expr>, QueryError> {
        let mut parts = Vec::new();
        parts.extend(self.all()?);
        while self.operator(&["OR", "O"]) {
            self.at += 1;
            parts.extend(self.all()?);
        }
        Ok(joined(parts, Expr::Or))
    }

    fn all(&mut self) -> Result<Option<Expr>, QueryError> {
        let mut parts = Vec::new();
        while let Some(token) = self.peek() {
            if *token == Token::Close || self.operator(&["OR", "O"]) {
                break;
            }
            if self.operator(&["AND", "Y"]) {
                self.at += 1;
                continue;
            }
            parts.extend(self.one()?);
        }
        Ok(joined(parts, Expr::And))
    }

    fn one(&mut self) -> Result<Option<Expr>, QueryError> {
        if self.peek() == Some(&Token::Minus) || self.operator(&["NOT", "NO"]) {
            self.at += 1;
            return Ok(match self.peek() {
                None | Some(Token::Close) => None,
                _ => self.one()?.map(|inner| Expr::Not(Box::new(inner))),
            });
        }
        let Some(token) = self.tokens.get(self.at).cloned() else {
            return Ok(None);
        };
        self.at += 1;
        match token {
            Token::Open => {
                let inner = self.any()?;
                if self.peek() == Some(&Token::Close) {
                    self.at += 1;
                }
                Ok(inner)
            }
            Token::Word {
                field: Some(field),
                text,
                quoted,
            } => self.filter(&field.to_lowercase(), &text, quoted),
            Token::Word { text, quoted, .. } => Ok(text_of(Field::Any, text, quoted)),
            Token::Close | Token::Minus => Ok(None),
        }
    }

    fn filter(&self, name: &str, value: &str, quoted: bool) -> Result<Option<Expr>, QueryError> {
        let field = match name {
            "from" | "de" => Some(Field::From),
            "to" | "para" | "cc" => Some(Field::To),
            "subject" | "asunto" => Some(Field::Subject),
            _ => None,
        };
        if let Some(field) = field {
            return Ok(text_of(field, value.to_owned(), quoted));
        }
        if value.is_empty() {
            return Ok(None);
        }
        let key: String = fold(value).to_lowercase();
        let unknown = || QueryError::Value(name.to_owned(), value.to_owned());
        Ok(Some(match name {
            "in" | "en" => Expr::In(match key.as_str() {
                "all" | "anywhere" | "todo" | "todas" => Place::Everywhere,
                "inbox" | "entrada" => Place::Role(FolderRole::Inbox),
                "sent" | "enviados" => Place::Role(FolderRole::Sent),
                "draft" | "drafts" | "borradores" => Place::Role(FolderRole::Drafts),
                "trash" | "papelera" => Place::Role(FolderRole::Trash),
                "spam" | "junk" => Place::Role(FolderRole::Junk),
                "archive" | "archivo" => Place::Role(FolderRole::Archive),
                _ => Place::Named(value.to_owned()),
            }),
            "is" | "es" => Expr::Is(match key.as_str() {
                "unread" | "noleido" | "no-leido" | "sinleer" => State::Unread,
                "read" | "leido" => State::Read,
                "starred" | "flagged" | "destacado" => State::Starred,
                "answered" | "replied" | "respondido" => State::Answered,
                "draft" | "borrador" => State::Draft,
                _ => return Err(unknown()),
            }),
            "has" | "tiene" => match key.as_str() {
                "attachment" | "attachments" | "adjunto" | "adjuntos" => Expr::HasAttachment,
                _ => return Err(unknown()),
            },
            "before" | "antes" => Expr::Before(self.day(&key, value)?),
            _ => Expr::Since(self.day(&key, value)?),
        }))
    }

    /// `2026-01-31`, `31/1/2026`, `2026-01`, `2026`, `hoy`, `ayer`, `7d`, `2m`.
    fn day(&self, key: &str, value: &str) -> Result<Day, QueryError> {
        let wrong = || QueryError::Date(value.to_owned());
        match key {
            "today" | "hoy" => return Ok(self.today),
            "yesterday" | "ayer" => return Ok(self.today.minus(1)),
            _ => {}
        }
        if let Some(unit) = key.chars().last().filter(char::is_ascii_alphabetic) {
            let amount: i64 = key[..key.len() - 1].parse().map_err(|_| wrong())?;
            let days = match unit {
                'd' => 1,
                'w' | 's' => 7,
                'm' => 30,
                'y' | 'a' => 365,
                _ => return Err(wrong()),
            };
            if !(0..=40_000).contains(&(amount.saturating_mul(days))) {
                return Err(wrong());
            }
            return Ok(self.today.minus(amount * days));
        }
        let parts: Option<Vec<u32>> = key
            .split(['-', '/', '.'])
            .map(|part| part.parse().ok())
            .collect();
        let date = match parts.ok_or_else(wrong)?[..] {
            [year] if year > 31 => Day::new(year as i32, 1, 1),
            [year, month] if year > 31 => Day::new(year as i32, month, 1),
            [year, month, day] if year > 31 => Day::new(year as i32, month, day),
            [day, month, year] => Day::new(year as i32, month, day),
            _ => None,
        };
        date.ok_or_else(wrong)
    }
}

fn text_of(field: Field, text: String, exact: bool) -> Option<Expr> {
    // Sin letras ni números no hay nada que buscar.
    text.chars()
        .any(char::is_alphanumeric)
        .then_some(Expr::Text { field, text, exact })
}

/// Quita el plural: «facturas» encuentra también «factura», y «reuniones»,
/// «reunión». Como se busca por el principio, el resto de formas ya encajan.
fn stem(word: &str) -> &str {
    if word.chars().count() <= 4 || !word.chars().all(char::is_alphabetic) {
        return word;
    }
    let is_vowel = |c: char| "aeiouáéíóú".contains(c.to_lowercase().next().unwrap_or(c));
    // Las dos últimas letras son ASCII si son «es» o «s»: se puede cortar ahí.
    let ends_with = |suffix: &str| {
        word.len() > suffix.len()
            && word.is_char_boundary(word.len() - suffix.len())
            && word[word.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    };
    let root_of = |suffix: &str| &word[..word.len() - suffix.len()];
    if ends_with("es") && root_of("es").chars().last().is_some_and(|c| !is_vowel(c)) {
        return root_of("es");
    }
    if ends_with("s") && root_of("s").chars().last().is_some_and(is_vowel) {
        return root_of("s");
    }
    word
}

/// Quita tildes y diéresis de las letras latinas.
fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' => 'A',
            'É' | 'È' | 'Ë' | 'Ê' => 'E',
            'Í' | 'Ì' | 'Ï' | 'Î' => 'I',
            'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'O',
            'Ú' | 'Ù' | 'Ü' | 'Û' => 'U',
            'Ñ' => 'N',
            'Ç' => 'C',
            other => other,
        })
        .collect()
}

/// Un texto como consulta FTS5. Va entre comillas: nada se interpreta.
fn fts(field: Field, text: &str, exact: bool) -> String {
    let quote = |text: &str| format!("\"{}\"", text.replace('"', "\"\""));
    let column = match field {
        Field::Any => "",
        Field::From => "sender : ",
        Field::To => "recipients : ",
        Field::Subject => "subject : ",
    };
    if exact {
        format!("{column}{}", quote(text))
    } else {
        format!("{column}{}*", quote(stem(text)))
    }
}

/// La consulta sin lo que busca en el texto: solo sus filtros (`in:`, `is:`,
/// fechas, `from:`…). `None` si no tiene ninguno.
///
/// Sirve para aplicar los mismos filtros a lo que se encuentra por
/// significado. Un `OR` o una negación que mezclen texto y filtros se dejan
/// fuera enteros: se filtra de menos, nunca de más.
pub fn filters(expr: &Expr) -> Option<Expr> {
    match expr {
        Expr::And(parts) => joined(parts.iter().filter_map(filters).collect(), Expr::And),
        Expr::Text {
            field: Field::From | Field::To,
            ..
        } => Some(expr.clone()),
        other if has_free_text(other) => None,
        other => Some(other.clone()),
    }
}

fn has_free_text(expr: &Expr) -> bool {
    match expr {
        Expr::And(parts) | Expr::Or(parts) => parts.iter().any(has_free_text),
        Expr::Not(inner) => has_free_text(inner),
        Expr::Text { field, .. } => matches!(field, Field::Any | Field::Subject),
        _ => false,
    }
}

/// Lo que la consulta busca en el texto, tal como se escribió, para
/// compararlo por significado. Vacío si solo tiene filtros.
pub fn free_text(expr: &Expr) -> String {
    fn collect(expr: &Expr, out: &mut Vec<String>) {
        match expr {
            Expr::And(parts) | Expr::Or(parts) => parts.iter().for_each(|part| collect(part, out)),
            Expr::Text {
                field: Field::Any | Field::Subject,
                text,
                ..
            } => out.push(text.clone()),
            _ => {}
        }
    }
    let mut words = Vec::new();
    collect(expr, &mut words);
    words.join(" ")
}

/// Condición SQL sobre `message m JOIN folder f`.
#[derive(Debug, Default)]
pub(crate) struct Sql {
    pub condition: String,
    pub params: Vec<Value>,
    /// Consulta FTS5 con los textos que deben aparecer, para resaltarlos.
    pub highlight: Option<String>,
}

pub(crate) fn sql(expr: &Expr) -> Sql {
    let mut out = Sql::default();
    out.write(expr);
    // La papelera y el correo no deseado solo salen si se piden.
    if !mentions_place(expr) {
        out.condition = format!(
            "(f.role IS NULL OR f.role NOT IN ('trash', 'junk')) AND {}",
            out.condition
        );
    }
    let mut texts = Vec::new();
    positive_texts(expr, &mut texts);
    out.highlight = (!texts.is_empty()).then(|| texts.join(" OR "));
    out
}

fn mentions_place(expr: &Expr) -> bool {
    match expr {
        Expr::And(parts) | Expr::Or(parts) => parts.iter().any(mentions_place),
        Expr::Not(inner) => mentions_place(inner),
        Expr::In(_) => true,
        _ => false,
    }
}

fn positive_texts(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::And(parts) | Expr::Or(parts) => {
            for part in parts {
                positive_texts(part, out);
            }
        }
        Expr::Text { field, text, exact } => out.push(format!("({})", fts(*field, text, *exact))),
        _ => {}
    }
}

impl Sql {
    fn param(&mut self, value: impl Into<Value>) {
        self.params.push(value.into());
        self.condition.push('?');
    }

    fn matching(&mut self, query: String) {
        self.condition
            .push_str("m.id IN (SELECT rowid FROM message_fts WHERE message_fts MATCH ");
        self.param(query);
        self.condition.push(')');
    }

    fn list(&mut self, parts: &[&Expr], separator: &str) {
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                self.condition.push_str(separator);
            }
            self.write(part);
        }
    }

    fn write(&mut self, expr: &Expr) {
        match expr {
            Expr::And(parts) => {
                // Los textos se buscan juntos: el índice los cruza mucho antes.
                let (texts, others): (Vec<&Expr>, Vec<&Expr>) = parts
                    .iter()
                    .partition(|part| matches!(part, Expr::Text { .. }));
                self.condition.push('(');
                if !texts.is_empty() {
                    let all: Vec<String> = texts
                        .iter()
                        .filter_map(|part| match part {
                            Expr::Text { field, text, exact } => {
                                Some(format!("({})", fts(*field, text, *exact)))
                            }
                            _ => None,
                        })
                        .collect();
                    self.matching(all.join(" AND "));
                    if !others.is_empty() {
                        self.condition.push_str(" AND ");
                    }
                }
                self.list(&others, " AND ");
                self.condition.push(')');
            }
            Expr::Or(parts) => {
                self.condition.push('(');
                self.list(&parts.iter().collect::<Vec<_>>(), " OR ");
                self.condition.push(')');
            }
            Expr::Not(inner) => {
                self.condition.push_str("NOT ");
                self.write(inner);
            }
            Expr::Text { field, text, exact } => self.matching(fts(*field, text, *exact)),
            Expr::In(Place::Everywhere) => self.condition.push('1'),
            Expr::In(Place::Role(FolderRole::Archive)) => {
                self.condition
                    .push_str("coalesce(f.role, '') IN ('archive', 'all')");
            }
            Expr::In(Place::Role(role)) => {
                self.condition.push_str("coalesce(f.role, '') = ");
                self.param(role.as_str().to_owned());
            }
            Expr::In(Place::Named(name)) => {
                // El nombre entero o el último tramo: «Proyectos/Lanzamiento».
                self.condition.push_str(
                    "('/' || lower(replace(f.path, coalesce(f.delimiter, '/'), '/'))) LIKE ",
                );
                let escaped = name
                    .to_lowercase()
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                self.param(format!("%/{escaped}"));
                self.condition.push_str(" ESCAPE '\\'");
            }
            Expr::Is(state) => self.condition.push_str(match state {
                State::Unread => "m.seen = 0",
                State::Read => "m.seen = 1",
                State::Starred => "m.flagged = 1",
                State::Answered => "m.answered = 1",
                State::Draft => "m.draft = 1",
            }),
            Expr::HasAttachment => self.condition.push_str("m.has_attachments = 1"),
            Expr::Before(day) | Expr::Since(day) => {
                self.condition.push_str(if matches!(expr, Expr::Before(_)) {
                    "coalesce(m.date, 0) < unixepoch("
                } else {
                    "coalesce(m.date, 0) >= unixepoch("
                });
                self.param(day.iso());
                self.condition.push_str(", 'utc')");
            }
        }
    }
}

/// La consulta para un servidor. Puede encontrar de más, nunca de menos, en lo
/// que se sabe expresar: lo que trae se vuelve a filtrar con lo descargado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerQuery {
    /// Carpetas en las que buscar; `None` para todas las habituales.
    pub place: Option<Place>,
    /// Criterio de `SEARCH`, solo con caracteres ASCII.
    pub criteria: String,
}

/// Traduce la consulta a `SEARCH` de IMAP o, con `gmail`, a su extensión
/// `X-GM-RAW`. `None` si no hay nada que el servidor pueda buscar.
pub fn for_server(expr: &Expr, gmail: bool) -> Option<ServerQuery> {
    let parts: Vec<&Expr> = match expr {
        Expr::And(parts) => parts.iter().collect(),
        other => vec![other],
    };
    // En IMAP se busca dentro de una carpeta: solo se entiende una, y no
    // dentro de un «o» ni de un «no».
    let (places, rest): (Vec<&Expr>, Vec<&Expr>) =
        parts.iter().partition(|part| matches!(part, Expr::In(_)));
    if places.len() > 1 || rest.iter().any(|part| mentions_place(part)) {
        return None;
    }
    let place = places.first().and_then(|part| match part {
        Expr::In(place) => Some(place.clone()),
        _ => None,
    });
    let dialect = if gmail { gmail_term } else { imap_term };
    let terms: Vec<String> = rest
        .iter()
        .filter_map(|part| translate(part, dialect, gmail).map(|(text, _)| text))
        .collect();
    if terms.is_empty() {
        return None;
    }
    let all = terms.join(" ");
    Some(ServerQuery {
        place,
        criteria: if gmail {
            format!("X-GM-RAW {}", quoted(&all))
        } else {
            all
        },
    })
}

type Term = Option<(String, bool)>;

fn translate(expr: &Expr, term: fn(&Expr) -> Term, gmail: bool) -> Term {
    match expr {
        Expr::And(parts) => {
            let found: Vec<Term> = parts
                .iter()
                .map(|part| translate(part, term, gmail))
                .collect();
            let exact = found
                .iter()
                .all(|part| part.as_ref().is_some_and(|(_, exact)| *exact));
            let texts: Vec<String> = found.into_iter().flatten().map(|(text, _)| text).collect();
            (!texts.is_empty()).then(|| (format!("({})", texts.join(" ")), exact))
        }
        Expr::Or(parts) => {
            let found: Vec<(String, bool)> = parts
                .iter()
                .map(|part| translate(part, term, gmail))
                .collect::<Option<_>>()?;
            let exact = found.iter().all(|(_, exact)| *exact);
            let mut texts = found.into_iter().map(|(text, _)| text);
            if gmail {
                let all: Vec<String> = texts.collect();
                return Some((format!("({})", all.join(" OR ")), exact));
            }
            // En IMAP, OR lleva justo dos operandos.
            let first = texts.next()?;
            Some((
                texts.fold(first, |left, right| format!("OR {left} {right}")),
                exact,
            ))
        }
        // Negar algo aproximado quitaría resultados buenos.
        Expr::Not(inner) => match translate(inner, term, gmail)? {
            (text, true) if gmail => Some((format!("-{text}"), true)),
            (text, true) => Some((format!("NOT {text}"), true)),
            _ => None,
        },
        other => term(other),
    }
}

/// Cadena entre comillas de IMAP. Un salto de línea acabaría la orden y
/// empezaría otra, así que no pasa ningún carácter de control.
fn quoted(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
}

/// El trozo más largo que se puede mandar sin tildes: IMAP busca por trozos y
/// así se evita depender de cómo trate cada servidor las tildes.
fn ascii_part(text: &str) -> &str {
    text.split(|c: char| !c.is_ascii() || c.is_ascii_control())
        .max_by_key(|part| part.len())
        .unwrap_or_default()
        .trim()
}

fn imap_term(expr: &Expr) -> Term {
    Some(match expr {
        Expr::Text { field, text, exact } => {
            let wanted = if *exact { text } else { stem(text) };
            let part = ascii_part(wanted);
            if part.len() < 2 {
                return None;
            }
            let key = match field {
                Field::Any => "TEXT",
                Field::From => "FROM",
                // `cc:` y `para:` miran en los dos sitios.
                Field::To => {
                    return Some((
                        format!("OR TO {} CC {}", quoted(part), quoted(part)),
                        part == wanted,
                    ));
                }
                Field::Subject => "SUBJECT",
            };
            (format!("{key} {}", quoted(part)), part == wanted)
        }
        Expr::Is(state) => (
            match state {
                State::Unread => "UNSEEN",
                State::Read => "SEEN",
                State::Starred => "FLAGGED",
                State::Answered => "ANSWERED",
                State::Draft => "DRAFT",
            }
            .to_owned(),
            true,
        ),
        Expr::Before(day) => (format!("SENTBEFORE {}", day.imap()), true),
        Expr::Since(day) => (format!("SENTSINCE {}", day.imap()), true),
        _ => return None,
    })
}

fn gmail_term(expr: &Expr) -> Term {
    let date = |day: &Day| format!("{:04}/{:02}/{:02}", day.year, day.month, day.day);
    let term = match expr {
        Expr::Text { field, text, .. } => {
            // Gmail no distingue tildes. Las comillas propias estorbarían.
            let plain = fold(text).replace(['"', '\\'], " ");
            if !plain.is_ascii() {
                return None;
            }
            let prefix = match field {
                Field::Any => "",
                Field::From => "from:",
                Field::To => "to:",
                Field::Subject => "subject:",
            };
            format!("{prefix}\"{}\"", plain.trim())
        }
        Expr::Is(state) => match state {
            State::Unread => "is:unread".into(),
            State::Read => "is:read".into(),
            State::Starred => "is:starred".into(),
            State::Draft => "in:drafts".into(),
            State::Answered => return None,
        },
        Expr::HasAttachment => "has:attachment".into(),
        Expr::Before(day) => format!("before:{}", date(day)),
        Expr::Since(day) => format!("after:{}", date(day)),
        _ => return None,
    };
    Some((term, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Day = Day {
        year: 2026,
        month: 3,
        day: 1,
    };

    fn read(input: &str) -> Expr {
        parse(input, TODAY).unwrap().unwrap()
    }

    fn word(text: &str) -> Expr {
        Expr::Text {
            field: Field::Any,
            text: text.into(),
            exact: false,
        }
    }

    #[test]
    fn filters_and_free_text_combine() {
        assert_eq!(
            read("from:bea is:unread \"visto bueno\" -subject:boletín"),
            Expr::And(vec![
                Expr::Text {
                    field: Field::From,
                    text: "bea".into(),
                    exact: false
                },
                Expr::Is(State::Unread),
                Expr::Text {
                    field: Field::Any,
                    text: "visto bueno".into(),
                    exact: true
                },
                Expr::Not(Box::new(Expr::Text {
                    field: Field::Subject,
                    text: "boletín".into(),
                    exact: false
                })),
            ])
        );
        assert_eq!(read("de:bea"), read("FROM:bea"));
        assert_eq!(read("es:destacado"), read("is:starred"));
        assert_eq!(read("tiene:adjunto"), Expr::HasAttachment);
    }

    #[test]
    fn or_and_parentheses_group() {
        assert_eq!(
            read("a1 (b1 OR c1) NOT d1"),
            Expr::And(vec![
                word("a1"),
                Expr::Or(vec![word("b1"), word("c1")]),
                Expr::Not(Box::new(word("d1"))),
            ])
        );
        assert_eq!(
            read("a1 b1 O c1"),
            Expr::Or(vec![Expr::And(vec![word("a1"), word("b1")]), word("c1")])
        );
    }

    #[test]
    fn half_written_queries_are_harmless() {
        for nothing in [
            "", "  ", "from:", "-", "(", ")", "()", "OR", "NOT", "in:", "---", "\"",
        ] {
            assert_eq!(parse(nothing, TODAY), Ok(None), "{nothing:?}");
        }
        assert_eq!(read("(hola"), word("hola"));
        assert_eq!(read("hola) mundo"), read("hola mundo"));
        assert_eq!(read("re:algo"), word("re:algo"));
        assert_eq!(read("https://x.test/a"), word("https://x.test/a"));
        assert_eq!(read("hola OR"), word("hola"));
    }

    #[test]
    fn dates_are_understood_or_explained() {
        let since = |text: &str| match read(&format!("desde:{text}")) {
            Expr::Since(day) => day.iso(),
            other => panic!("{other:?}"),
        };
        assert_eq!(since("2026-01-31"), "2026-01-31");
        assert_eq!(since("31/1/2026"), "2026-01-31");
        assert_eq!(since("2025-12"), "2025-12-01");
        assert_eq!(since("2025"), "2025-01-01");
        assert_eq!(since("hoy"), "2026-03-01");
        assert_eq!(since("ayer"), "2026-02-28");
        assert_eq!(since("60d"), "2025-12-31");
        assert_eq!(
            Day::new(2024, 2, 29).unwrap().minus(366).iso(),
            "2023-02-28"
        );
        for bad in [
            "2026-02-30",
            "mañana",
            "13/13/2026",
            "d",
            "99999999y",
            "1-2",
        ] {
            assert!(
                matches!(
                    parse(&format!("before:{bad}"), TODAY),
                    Err(QueryError::Date(_))
                ),
                "{bad}"
            );
        }
        assert!(matches!(
            parse("is:raro", TODAY),
            Err(QueryError::Value(_, _))
        ));
    }

    #[test]
    fn plurals_are_reduced() {
        for (word, root) in [
            ("facturas", "factura"),
            ("reuniones", "reunion"),
            ("mes", "mes"),
            ("lunes", "lun"),
            ("jueves", "juev"),
            ("CSS", "CSS"),
            ("FACTURAS", "FACTURA"),
            ("Ñandúes", "Ñandúe"),
            ("canciónes", "canción"),
            ("express", "express"),
            ("bea@x", "bea@x"),
        ] {
            assert_eq!(stem(word), root, "{word}");
        }
    }

    fn imap(input: &str) -> Option<ServerQuery> {
        for_server(&read(input), false)
    }

    #[test]
    fn servers_get_what_they_can_search() {
        let query = imap("from:bea facturas is:unread before:2026-02-01").unwrap();
        assert_eq!(
            query.criteria,
            r#"FROM "bea" TEXT "factura" UNSEEN SENTBEFORE 1-Feb-2026"#
        );
        // Con tildes se manda un trozo.
        assert_eq!(imap("reunión").unwrap().criteria, r#"TEXT "reuni""#);
        // Negar un trozo quitaría de más.
        assert_eq!(imap("plan -reunión").unwrap().criteria, r#"TEXT "plan""#);
        assert_eq!(
            imap("plan -boletin").unwrap().criteria,
            r#"TEXT "plan" NOT TEXT "boletin""#
        );
        assert_eq!(
            imap("uno OR dos OR tres").unwrap().criteria,
            r#"OR OR TEXT "uno" TEXT "dos" TEXT "tres""#
        );
        assert_eq!(imap("has:attachment"), None);
        assert_eq!(imap("in:trash OR hola"), None);
        assert_eq!(
            imap("in:papelera hola").unwrap().place,
            Some(Place::Role(FolderRole::Trash))
        );
    }

    #[test]
    fn nothing_escapes_the_quotes() {
        let query = imap("subject:\"a\\\"").unwrap();
        assert_eq!(query.criteria, r#"SUBJECT "a\\""#);
        let query = for_server(&read("de:\"x\r\nA1 DELETE INBOX\""), false).unwrap();
        assert!(!query.criteria.contains(['\r', '\n']));
        let query = for_server(&read("de:\"x\r\nA1 DELETE INBOX\""), true).unwrap();
        assert!(!query.criteria.contains(['\r', '\n']));
    }

    #[test]
    fn gmail_gets_its_own_language() {
        let query = for_server(
            &read("de:josé (factura OR recibo) -boletín has:attachment desde:2026-02-01"),
            true,
        )
        .unwrap();
        assert_eq!(
            query.criteria,
            r#"X-GM-RAW "from:\"jose\" (\"factura\" OR \"recibo\") -\"boletin\" has:attachment after:2026/02/01""#
        );
        assert_eq!(for_server(&read("会议"), true), None);
    }
}
