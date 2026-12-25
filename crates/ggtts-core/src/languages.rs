//! What a language name means on a loaded model: the names `load.language` and `render.read_language` take, the model
//! file's own table of names and rows, and the rule that picks one row or refuses.
//!
//! A talker is told its language by a row of its codec embedding. The file may say which row speaks which language
//! ([`NAMES_KEY`] and [`IDS_KEY`]), and that statement wins. A name the file lacks falls back to a built-in row for the
//! ten names that have always had one ([`fixed_row`]). `yue` (Cantonese) and `cmn` (Mandarin) have none: they are
//! answered by the file, or by what is known about a released file ([`Identity`]), and refused otherwise. A `chinese`
//! row alone does not say which Chinese it speaks, so nothing here ever guesses.
//!
//! No engine type and no file is read here: [`Declared::parse`] takes the two lists, [`settle`] picks the row a load
//! prompts with, [`for_read`] the row one read does, and [`listing`] says what a loaded model speaks, and why it lacks
//! the rest.

use std::collections::HashMap;

use crate::options::LANGUAGES;

/// The GGUF key of the languages' names: a list of strings.
pub const NAMES_KEY: &str = "qwen3-tts.codec.language_names";
/// The GGUF key of the languages' rows, in the order of [`NAMES_KEY`]: a list of 32-bit integers.
pub const IDS_KEY: &str = "qwen3-tts.codec.language_ids";

/// The option a load's refusal is about. An engine error for a refused language starts with it and a colon, so a
/// binding can name the option without reading the sentence.
pub const OPTION: &str = "load.language";

/// The value that prompts with no language. It is never looked up in a file.
pub const AUTO: &str = "auto";

/// The value an unset `load.language` means.
pub const DEFAULT: &str = "zh";

/// A language `load.language` can name: its value there, the long name a file may use instead, its title for a
/// person, and its built-in row.
struct Code {
    code: &'static str,
    name: &'static str,
    title: &'static str,
    /// The row of the reference CLI's table (`src/main.cpp:679-689`). None for a language that table does not have,
    /// which only a file or a release can answer.
    fixed: Option<i32>,
}

const fn code(code: &'static str, name: &'static str, title: &'static str, fixed: Option<i32>) -> Code {
    Code {
        code,
        name,
        title,
        fixed,
    }
}

const CODES: [Code; 12] = [
    code("en", "english", "English", Some(2050)),
    code("ru", "russian", "Russian", Some(2069)),
    code("zh", "chinese", "Chinese", Some(2055)),
    code("ja", "japanese", "Japanese", Some(2058)),
    code("ko", "korean", "Korean", Some(2064)),
    code("de", "german", "German", Some(2053)),
    code("fr", "french", "French", Some(2061)),
    code("es", "spanish", "Spanish", Some(2054)),
    code("it", "italian", "Italian", Some(2070)),
    code("pt", "portuguese", "Portuguese", Some(2071)),
    code("yue", "cantonese", "Cantonese", None),
    code("cmn", "mandarin", "Mandarin", None),
];

fn code_of(name: &str) -> Option<&'static Code> {
    CODES.iter().find(|c| c.code == name || c.name == name)
}

/// The built-in row of a language, by its code or its long name: -1 for `auto`, and none for `yue`, `cmn` and any name
/// the reference CLI's table does not have.
pub fn fixed_row(lang: &str) -> Option<i32> {
    if lang == AUTO {
        return Some(-1);
    }
    code_of(lang).and_then(|c| c.fixed)
}

/// One of the two lists as a file holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Field<T> {
    Absent,
    /// The key is there, but it is not a list of the right type.
    WrongType,
    Is(Vec<T>),
}

/// One name of a file's table and its row.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// As the file spells it.
    pub name: String,
    pub row: i32,
}

impl Entry {
    /// Names are compared in lower case, as speaker names are. A regional tag (`zh-hk`) stays a name of its own.
    fn is(&self, name: &str) -> bool {
        self.name.to_lowercase() == name
    }

    fn code(&self) -> Option<&'static Code> {
        code_of(&self.name.to_lowercase())
    }
}

/// The languages a model file declares.
#[derive(Debug, Clone, PartialEq)]
pub enum Declared {
    /// The file has no language table, or an empty one.
    Nothing,
    /// The table cannot be trusted, and why. None of its pairs is used. `moved` is what it says against the built-in
    /// rows, where its two lists have one length: the first entry of each language it puts on another row.
    Malformed {
        defect: String,
        moved: Vec<Entry>,
    },
    Table(Vec<Entry>),
}

impl Declared {
    /// The table of a file whose talker has `rows` rows.
    pub fn parse(names: Field<String>, ids: Field<i32>, rows: i32) -> Declared {
        let malformed = |defect: String| Declared::Malformed {
            defect,
            moved: Vec::new(),
        };
        let (names, ids) = match (names, ids) {
            (Field::Absent, Field::Absent) => return Declared::Nothing,
            (Field::WrongType, _) => return malformed(format!("{NAMES_KEY} is not a list of strings")),
            (_, Field::WrongType) => return malformed(format!("{IDS_KEY} is not a list of 32-bit integers")),
            (Field::Is(_), Field::Absent) => return malformed(format!("it has {NAMES_KEY} and no {IDS_KEY}")),
            (Field::Absent, Field::Is(_)) => return malformed(format!("it has {IDS_KEY} and no {NAMES_KEY}")),
            (Field::Is(names), Field::Is(ids)) => (names, ids),
        };
        if names.len() != ids.len() {
            return malformed(format!(
                "{NAMES_KEY} has {} names and {IDS_KEY} has {} ids",
                names.len(),
                ids.len()
            ));
        }
        if names.is_empty() {
            return Declared::Nothing;
        }
        let entries: Vec<Entry> = names
            .into_iter()
            .zip(ids)
            .map(|(name, row)| Entry { name, row })
            .collect();
        match defect_in(&entries, rows) {
            Some(defect) => Declared::Malformed {
                defect,
                moved: moved_in(entries),
            },
            None => Declared::Table(entries),
        }
    }

    /// The table a release's file is known to have ([`ReleaseLanguages::declares`]).
    pub fn of_release(release: &ReleaseLanguages) -> Declared {
        Declared::Table(
            release
                .declares
                .iter()
                .map(|(name, row)| Entry {
                    name: name.to_string(),
                    row: *row,
                })
                .collect(),
        )
    }

    /// Why the table is not used, where it is not.
    pub fn defect(&self) -> Option<&str> {
        match self {
            Declared::Malformed { defect, .. } => Some(defect),
            _ => None,
        }
    }
}

/// The first thing wrong with a table whose lists have one length. The same name twice on one row is harmless. It runs
/// on every load, so a list too long for the talker is refused by its length, and each name is looked at once.
fn defect_in(entries: &[Entry], rows: i32) -> Option<String> {
    // A header can give any number.
    let rows = rows.max(0);
    if entries.len() > rows as usize {
        return Some(format!(
            "it has {} names, and the talker has {rows} rows",
            entries.len()
        ));
    }
    let mut seen: HashMap<String, &Entry> = HashMap::new();
    for e in entries {
        if e.name.trim().is_empty() {
            return Some(format!("the name for row {} is empty", e.row));
        }
        if !(0..rows).contains(&e.row) {
            return Some(format!(
                "\"{}\" is row {}, and the talker has rows 0 to {}",
                shown(&e.name),
                e.row,
                rows - 1
            ));
        }
        let language = e.code().map_or_else(|| e.name.to_lowercase(), |c| c.code.to_string());
        let first = *seen.entry(language).or_insert(e);
        if first.row != e.row {
            return Some(format!(
                "\"{}\" and \"{}\" name one language on two rows, {} and {}",
                shown(&first.name),
                shown(&e.name),
                first.row,
                e.row
            ));
        }
    }
    None
}

/// The first entry of each language that is not on its built-in row.
fn moved_in(entries: Vec<Entry>) -> Vec<Entry> {
    let mut moved: Vec<Entry> = Vec::new();
    for e in entries {
        let Some(c) = e.code() else { continue };
        if c.fixed.is_some_and(|row| row != e.row) && entry_of(&moved, c).is_none() {
            moved.push(e);
        }
    }
    moved
}

fn entry_of<'a>(entries: &'a [Entry], c: &Code) -> Option<&'a Entry> {
    entries.iter().find(|e| e.code().is_some_and(|o| o.code == c.code))
}

/// A file's name as a message shows it. A control character or a line break is written out, so it cannot act on a
/// terminal or a log, and a long name is cut.
fn shown(name: &str) -> String {
    const CHARS: usize = 40;
    let mut out: String = name.chars().take(CHARS).flat_map(char::escape_debug).collect();
    if name.chars().nth(CHARS).is_some() {
        out.push_str("...");
    }
    out
}

/// A table's names as a message shows them: the first ones, and how many more there are.
fn shown_names(entries: &[Entry]) -> String {
    const NAMES: usize = 20;
    let first: Vec<_> = entries.iter().take(NAMES).map(|e| shown(&e.name)).collect();
    let mut out = first.join(", ");
    if entries.len() > NAMES {
        out.push_str(&format!(" and {} more", entries.len() - NAMES));
    }
    out
}

/// What is known about the languages of a released model: the table its file declares, and the languages its publisher
/// says those rows speak.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReleaseLanguages {
    /// The names in the file's table, with their rows, in the file's order.
    pub declares: &'static [(&'static str, i32)],
    /// A `load.language` value the file does not declare, and the declared name whose row speaks it.
    pub reads: &'static [(&'static str, &'static str)],
}

/// A released model, as far as its languages go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Known {
    /// The release's name in the catalogue.
    pub model: &'static str,
    /// [`ReleaseLanguages::reads`].
    pub reads: &'static [(&'static str, &'static str)],
}

impl Known {
    fn name_for(&self, code: &str) -> Option<&'static str> {
        self.reads.iter().find(|(c, _)| *c == code).map(|(_, name)| *name)
    }
}

/// Which release a loaded file is. Only the file's content can say: a fine-tune and the model it was made from can
/// have the same header and the same size.
#[derive(Debug, Clone, PartialEq)]
pub enum Identity {
    Release(Known),
    /// The file is no release that says more about its languages than the file does.
    Unknown,
    /// The file has the size of these releases, and its content has not been compared yet.
    Unchecked(Vec<Known>),
    /// The file has the size of these releases, and its content could not be read.
    Unreadable {
        like: Vec<Known>,
        why: String,
    },
}

fn models(known: &[Known]) -> String {
    known.iter().map(|k| k.model).collect::<Vec<_>>().join(" or ")
}

/// The row the file's own table gives `asked`, or the row its release is known to speak it on.
fn stated(asked: &str, declared: &Declared, identity: &Identity) -> Option<i32> {
    let Declared::Table(entries) = declared else {
        return None;
    };
    let code = code_of(asked);
    let named = |name: &str| entries.iter().find(|e| e.is(name)).map(|e| e.row);
    named(asked)
        .or_else(|| code.and_then(|c| named(c.code).or_else(|| named(c.name))))
        .or_else(|| {
            let Identity::Release(known) = identity else {
                return None;
            };
            stated(known.name_for(code?.code)?, declared, &Identity::Unknown)
        })
}

/// The row `asked` prompts with, or the sentence to refuse it with. `asked` is a value of `load.language` (a Rust
/// caller may also give a long name, or any name the file declares). In order: the file's own table, what is known
/// about the release, the built-in row.
pub fn resolve(asked: &str, declared: &Declared, identity: &Identity) -> Result<i32, String> {
    answer(asked, declared, identity).map_err(|why| match code_of(asked) {
        // Whoever gave no language is told where this one came from.
        Some(c) if c.code == DEFAULT => format!("{OPTION}: {why} With no language given, ggtts asks for zh."),
        Some(_) => format!("{OPTION}: {why}"),
        None => why,
    })
}

/// [`resolve`], with a refusal that names no option.
fn answer(asked: &str, declared: &Declared, identity: &Identity) -> Result<i32, String> {
    if asked == AUTO {
        return Ok(-1);
    }
    if let Some(row) = stated(asked, declared, identity) {
        return Ok(row);
    }
    let Some(c) = code_of(asked) else {
        return Err(format!("unknown language: {asked}"));
    };
    let refused = |why: String| Err(format!("{} ({}) refused: {why}", c.code, c.title));
    match (declared, c.fixed) {
        (Declared::Malformed { defect, moved }, fixed) => match (fixed, entry_of(moved, c)) {
            (Some(row), None) => Ok(row),
            (Some(row), Some(own)) => refused(format!(
                "this model file's language table is malformed: {defect}. It puts \"{}\" on row {}, and the built-in \
                 row is {row}, so ggtts cannot tell which one speaks it.{}",
                shown(&own.name),
                own.row,
                still_working(moved)
            )),
            (None, _) => refused(format!(
                "this model file's language table is malformed: {defect}.{}",
                still_working(moved)
            )),
        },
        (Declared::Nothing, Some(row)) => Ok(row),
        (Declared::Nothing, None) => refused(format!(
            "this model file has no language table ({NAMES_KEY}), so ggtts cannot tell which Chinese it speaks. {}",
            Instead::of(c, declared, identity).advice(c)
        )),
        (Declared::Table(entries), Some(row)) => {
            // The built-in row is only a guess about this file. Where the file gives that row to another language, the
            // guess is wrong.
            match entries.iter().find(|e| e.row == row && e.code().is_some()) {
                None => Ok(row),
                Some(other) => refused(format!(
                    "this model file does not declare it, and its row {row}, the built-in row for {}, is \"{}\". {}",
                    c.code,
                    shown(&other.name),
                    Instead::of(c, declared, identity).advice(c)
                )),
            }
        }
        (Declared::Table(entries), None) => {
            let instead = Instead::of(c, declared, identity);
            let advice = instead.advice(c);
            let undeclared = format!(
                "this model file does not declare it (it declares {}){}",
                shown_names(entries),
                if instead.chinese && instead.stated.is_empty() {
                    ", so ggtts cannot tell which Chinese it speaks"
                } else {
                    ""
                }
            );
            match identity {
                Identity::Release(known) if known.reads.iter().any(|(k, _)| *k == "yue") => refused(format!(
                    "this model ({}) reads Chinese text in Cantonese and has no {}. Use yue or zh for Cantonese, or \
                     load a model whose file declares {}.",
                    known.model, c.title, c.code
                )),
                Identity::Unreadable { like, why } => refused(format!(
                    "this model file does not declare it, and ggtts could not read the file to check it against {} \
                     ({why}). {advice}",
                    models(like)
                )),
                Identity::Unchecked(like) => refused(format!(
                    "{undeclared}. It has the size of {}, which reads Chinese text in Cantonese. {advice}",
                    models(like)
                )),
                Identity::Release(_) | Identity::Unknown => refused(format!("{undeclared}. {advice}")),
            }
        }
    }
}

/// What a model answers in place of a Chinese it does not have, so a refusal never recommends a value that would be
/// refused too. Empty for a language that is no Chinese.
#[derive(Default)]
struct Instead {
    /// `yue` or `cmn`, where the file or its release says it speaks it.
    stated: Vec<&'static Code>,
    /// `zh` is answered, by a row nobody says is one of `stated`.
    chinese: bool,
}

impl Instead {
    fn of(c: &Code, declared: &Declared, identity: &Identity) -> Instead {
        if c.fixed.is_some() && c.code != DEFAULT {
            return Instead::default();
        }
        let row = |o: &Code| stated(o.code, declared, identity);
        let stated: Vec<_> = CODES
            .iter()
            .filter(|o| o.fixed.is_none() && o.code != c.code && row(o).is_some())
            .collect();
        // `zh` itself asks no more here, so this goes one step deep.
        let chinese = c.code != DEFAULT
            && resolve(DEFAULT, declared, identity).is_ok_and(|zh| !stated.iter().any(|o| row(o) == Some(zh)));
        Instead { stated, chinese }
    }

    fn advice(&self, c: &Code) -> String {
        let mut answers: Vec<_> = self
            .stated
            .iter()
            .map(|o| format!("{} for {}", o.code, o.title))
            .collect();
        if self.chinese {
            answers.push(format!("{DEFAULT} for the Chinese it was trained on"));
        }
        if answers.is_empty() {
            answers.push("a language the file declares".into());
        }
        format!(
            "Use {}, or load a model whose file declares {}.",
            answers.join(" or "),
            c.code
        )
    }
}

/// ` These still work: ...`, for a file whose table is malformed: the built-in rows the table does not contradict.
fn still_working(moved: &[Entry]) -> String {
    let works = |c: &&Code| c.fixed.is_some() && entry_of(moved, c).is_none();
    let names: Vec<_> = CODES.iter().filter(works).map(|c| c.code).collect();
    if names.is_empty() {
        return String::new();
    }
    format!(" These still work: {}.", names.join(", "))
}

/// The releases a check of the file's content could match, when that would answer `asked`: none when the file or the
/// built-in row answers it, and none when no release of the file's size reads it, so a check that cannot change the
/// answer is never made.
fn worth_checking<'a>(asked: &str, declared: &Declared, identity: &'a Identity) -> Option<&'a [Known]> {
    let Identity::Unchecked(like) = identity else {
        return None;
    };
    let code = code_of(asked)?;
    (matches!(declared, Declared::Table(_))
        && resolve(asked, declared, identity).is_err()
        && like.iter().any(|k| k.name_for(code.code).is_some()))
    .then_some(like)
}

/// A model file's languages: its table, and which release it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Languages {
    pub declared: Declared,
    pub identity: Identity,
}

/// The row `asked` prompts with on a file, and the file's languages for a later [`listing`]. `identify` says which
/// release the file is: asked `false` it answers from what is already known, at no cost; asked `true` it may read the
/// whole file. It is asked `true` only when `asked` cannot be answered without it and the answer could be yes.
pub fn settle(
    asked: &str,
    declared: Declared,
    identify: impl Fn(bool) -> Identity,
) -> Result<(i32, Languages), String> {
    let mut identity = match declared {
        Declared::Table(_) => identify(false),
        // Without a table to read a release's row from, which release it is changes nothing.
        _ => Identity::Unknown,
    };
    if worth_checking(asked, &declared, &identity).is_some() {
        identity = identify(true);
    }
    let row = resolve(asked, &declared, &identity)?;
    Ok((row, Languages { declared, identity }))
}

/// The row one read prompts with on a loaded model: the row of `asked` (`render.read_language`), or, for a read that
/// gives none, `loaded`, the row the load chose ([`settle`]). `of` is what the load kept. It opens no file: a read must
/// not wait for a whole model file to be compared with a release, so a name only that could answer is refused, saying
/// how to have it compared. The refusal names no option, as the caller knows which one it took.
pub fn for_read(asked: Option<&str>, loaded: i32, of: &Languages) -> Result<i32, String> {
    let Some(asked) = asked else {
        return Ok(loaded);
    };
    let Languages { declared, identity } = of;
    answer(asked, declared, identity).map_err(|why| {
        let (Some(c), Some(like)) = (code_of(asked), worth_checking(asked, declared, identity)) else {
            return why;
        };
        format!(
            "{0} ({1}) refused: this model file does not declare it, and when this model was loaded ggtts had not \
             compared the file with {2}, which has its size and reads Chinese text in Cantonese. A read never makes \
             that comparison, and a load with {OPTION} {0} does. {3}",
            c.code,
            c.title,
            models(like),
            Instead::of(c, declared, identity).advice(c)
        )
    })
}

/// One row of a loaded model that `load.language` can name.
#[derive(Debug, Clone, PartialEq)]
pub struct Language {
    /// The value to ask for it by: the first of `asked_as`.
    pub code: &'static str,
    /// The row.
    pub id: i32,
    /// Every name the file declares for the row, as the file spells them.
    pub names: Vec<String>,
    /// Every `load.language` value that prompts with this row.
    pub asked_as: Vec<&'static str>,
    /// Whether an unset `load.language` prompts with this row.
    pub default: bool,
}

/// A `load.language` value a loaded model does not answer, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Unanswered {
    pub code: &'static str,
    pub why: String,
}

/// What a loaded model speaks, for a front end that offers a choice. Empty for an engine that takes no language.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listing {
    /// The languages the file declares, one per row, in the file's order. Empty for a file with no usable table, whose
    /// built-in rows still work but are no statement about the file.
    pub languages: Vec<Language>,
    /// The values that are refused, each with the refusal's own words.
    pub missing: Vec<Unanswered>,
    /// The values that may work: the file has a released model's size and is compared with it when one is first asked
    /// for. A front end should offer these.
    pub unchecked: Vec<Unanswered>,
    /// What is wrong with the file's table, when it is not used.
    pub defect: Option<String>,
}

impl Listing {
    /// The keys of the capability statement and the model catalogue: `languages`, `languages_missing`,
    /// `languages_unchecked` and `languages_defect`.
    pub fn json(&self) -> serde_json::Map<String, serde_json::Value> {
        let unanswered = |list: &[Unanswered]| {
            list.iter()
                .map(|m| serde_json::json!({"code": m.code, "why": m.why}))
                .collect::<Vec<_>>()
        };
        let languages: Vec<_> = self
            .languages
            .iter()
            .map(|l| {
                serde_json::json!({
                    "code": l.code,
                    "id": l.id,
                    "names": l.names,
                    "asked_as": l.asked_as,
                    "default": l.default,
                })
            })
            .collect();
        let mut out = serde_json::Map::new();
        out.insert("languages".into(), languages.into());
        out.insert("languages_missing".into(), unanswered(&self.missing).into());
        out.insert("languages_unchecked".into(), unanswered(&self.unchecked).into());
        out.insert("languages_defect".into(), self.defect.clone().into());
        out
    }
}

/// What a file speaks. It reads nothing: a file whose content has not been compared is listed as such.
pub fn listing(of: &Languages) -> Listing {
    let Languages { declared, identity } = of;
    let mut out = Listing {
        defect: declared.defect().map(String::from),
        ..Default::default()
    };
    // The names that say which Chinese come first, so a row that answers `yue` and `zh` is listed as `yue`.
    let (exact, rest): (Vec<_>, Vec<_>) = LANGUAGES
        .iter()
        .filter(|l| **l != AUTO)
        .partition(|l| fixed_row(l).is_none());
    let mut answered: Vec<(&'static str, i32)> = Vec::new();
    for l in exact.into_iter().chain(rest) {
        match resolve(l, declared, identity) {
            Ok(row) => answered.push((l, row)),
            Err(_) if worth_checking(l, declared, identity).is_some() => {
                let like = match identity {
                    Identity::Unchecked(like) => models(like),
                    _ => String::new(),
                };
                out.unchecked.push(Unanswered {
                    code: l,
                    why: format!(
                        "this model file does not declare {l}. It has the size of {like} and is checked against it \
                         the first time a load asks for {l}; the model catalogue lists that release's languages."
                    ),
                });
            }
            Err(e) => out.missing.push(Unanswered {
                code: l,
                why: e
                    .strip_prefix(OPTION)
                    .and_then(|e| e.strip_prefix(": "))
                    .unwrap_or(&e)
                    .to_string(),
            }),
        }
    }
    let default = answered.iter().find(|(l, _)| *l == DEFAULT).map(|(_, row)| *row);
    if let Declared::Table(entries) = declared {
        for e in entries {
            if out.languages.iter().any(|l| l.id == e.row) {
                continue;
            }
            let asked_as: Vec<_> = answered
                .iter()
                .filter(|(_, row)| *row == e.row)
                .map(|(l, _)| *l)
                .collect();
            // A row no `load.language` value names (a dialect the option does not list) is not offered.
            let Some(code) = asked_as.first().copied() else {
                continue;
            };
            out.languages.push(Language {
                code,
                id: e.row,
                names: entries
                    .iter()
                    .filter(|o| o.row == e.row)
                    .map(|o| o.name.clone())
                    .collect(),
                asked_as,
                default: default == Some(e.row),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: i32 = 3072;
    const CHINESE: [&str; 3] = [DEFAULT, "yue", "cmn"];
    const TEN: [(&str, i32); 10] = [
        ("chinese", 2055),
        ("english", 2050),
        ("german", 2053),
        ("italian", 2070),
        ("portuguese", 2071),
        ("spanish", 2054),
        ("japanese", 2058),
        ("korean", 2064),
        ("french", 2061),
        ("russian", 2069),
    ];
    const TEN_NAMES: &str = "chinese, english, german, italian, portuguese, spanish, japanese, korean, french, russian";
    const CANTONESE: Known = Known {
        model: "hk-test",
        reads: &[("yue", "chinese")],
    };

    fn table(pairs: &[(&str, i32)]) -> Declared {
        let (names, ids) = pairs.iter().map(|(n, r)| (n.to_string(), *r)).unzip();
        Declared::parse(Field::Is(names), Field::Is(ids), ROWS)
    }

    fn ten_and(more: &[(&str, i32)]) -> Declared {
        table(&TEN.iter().chain(more).copied().collect::<Vec<_>>())
    }

    /// The table of a file that has every built-in row where it was, and one defect after them.
    fn defect(more: &[(&str, i32)]) -> Declared {
        let d = ten_and(more);
        assert!(matches!(d, Declared::Malformed { .. }), "{more:?} is accepted");
        d
    }

    fn refusal(asked: &str, d: &Declared, i: &Identity) -> String {
        resolve(asked, d, i).expect_err(asked)
    }

    #[test]
    fn every_value_of_the_option_has_one_code() {
        for l in LANGUAGES.iter().filter(|l| **l != AUTO) {
            assert_eq!(CODES.iter().filter(|c| c.code == *l).count(), 1, "{l}");
        }
        assert_eq!(CODES.len(), LANGUAGES.len() - 1);
        for l in ["yue", "cmn", "cantonese", "mandarin"] {
            assert_eq!(fixed_row(l), None, "{l} has a built-in row");
        }
        assert_eq!(fixed_row(AUTO), Some(-1));
        for (name, row) in TEN {
            assert_eq!(fixed_row(name), Some(row), "{name}");
        }
    }

    /// The file's own table comes first: a name it adds, and a name it puts elsewhere.
    #[test]
    fn the_file_wins_over_the_built_in_rows() {
        let added = ten_and(&[("cmn", 2087), ("mandarin", 2087)]);
        assert_eq!(resolve("cmn", &added, &Identity::Unknown), Ok(2087));
        assert_eq!(resolve("mandarin", &added, &Identity::Unknown), Ok(2087));
        assert_eq!(resolve("zh", &added, &Identity::Unknown), Ok(2055));
        // The long name answers the code, and the code the long name.
        assert_eq!(resolve("cmn", &table(&[("Mandarin", 7)]), &Identity::Unknown), Ok(7));
        assert_eq!(resolve("chinese", &table(&[("ZH", 9)]), &Identity::Unknown), Ok(9));
        let moved = table(&[("chinese", 2050), ("english", 2055)]);
        assert_eq!(resolve("zh", &moved, &Identity::Unknown), Ok(2050));
        assert_eq!(resolve("en", &moved, &Identity::Unknown), Ok(2055));
        // A name only a Rust caller can ask for.
        assert_eq!(resolve("klingon", &table(&[("klingon", 5)]), &Identity::Unknown), Ok(5));
        assert_eq!(
            refusal("klingon", &added, &Identity::Unknown),
            "unknown language: klingon"
        );
        // `auto` is never looked up.
        assert_eq!(resolve(AUTO, &table(&[("auto", 5)]), &Identity::Unknown), Ok(-1));
    }

    #[test]
    fn a_name_the_file_lacks_keeps_its_built_in_row_unless_the_file_gives_it_away() {
        let short = table(&[("chinese", 2055)]);
        assert_eq!(resolve("ru", &short, &Identity::Unknown), Ok(2069));
        let taken = table(&[("chinese", 2069)]);
        assert_eq!(
            refusal("ru", &taken, &Identity::Unknown),
            "load.language: ru (Russian) refused: this model file does not declare it, and its row 2069, the built-in \
             row for ru, is \"chinese\". Use a language the file declares, or load a model whose file declares ru."
        );
        // A name ggtts does not know says nothing about the row.
        assert_eq!(
            resolve("zh", &table(&[("putonghua", 2055)]), &Identity::Unknown),
            Ok(2055)
        );
    }

    /// `yue` and `cmn` are never answered by a built-in row, whatever the file has.
    #[test]
    fn cantonese_and_mandarin_are_refused_with_the_reason() {
        let ten = ten_and(&[]);
        for (code, title) in [("yue", "Cantonese"), ("cmn", "Mandarin")] {
            assert_eq!(
                refusal(code, &ten, &Identity::Unknown),
                format!(
                    "load.language: {code} ({title}) refused: this model file does not declare it (it declares \
                     {TEN_NAMES}), so ggtts cannot tell which Chinese it speaks. Use zh for the Chinese it was trained \
                     on, or load a model whose file declares {code}."
                )
            );
            let nothing = Declared::parse(Field::Absent, Field::Absent, ROWS);
            assert_eq!(nothing, Declared::Nothing);
            assert_eq!(
                refusal(code, &nothing, &Identity::Unknown),
                format!(
                    "load.language: {code} ({title}) refused: this model file has no language table \
                     (qwen3-tts.codec.language_names), so ggtts cannot tell which Chinese it speaks. Use zh for the \
                     Chinese it was trained on, or load a model whose file declares {code}."
                )
            );
            assert_eq!(resolve("zh", &nothing, &Identity::Unknown), Ok(2055));
        }
        assert_eq!(table(&[]), Declared::Nothing);
    }

    #[test]
    fn a_cantonese_release_answers_yue_and_says_why_it_has_no_mandarin() {
        let release = Identity::Release(CANTONESE);
        let ten = ten_and(&[]);
        assert_eq!(resolve("yue", &ten, &release), Ok(2055));
        assert_eq!(resolve("cantonese", &ten, &release), Ok(2055));
        assert_eq!(resolve("zh", &ten, &release), Ok(2055));
        assert_eq!(
            refusal("cmn", &ten, &release),
            "load.language: cmn (Mandarin) refused: this model (hk-test) reads Chinese text in Cantonese and has no \
             Mandarin. Use yue or zh for Cantonese, or load a model whose file declares cmn."
        );
        // The release's row is the one its file gives the name, not the built-in one.
        assert_eq!(resolve("yue", &table(&[("chinese", 11)]), &release), Ok(11));
        // A release whose file declares Mandarin speaks both.
        let both = ten_and(&[("cmn", 2087)]);
        assert_eq!(resolve("yue", &both, &release), Ok(2055));
        assert_eq!(resolve("cmn", &both, &release), Ok(2087));
        assert_eq!(
            refusal(
                "yue",
                &ten,
                &Identity::Unreadable {
                    like: vec![CANTONESE],
                    why: "Permission denied".into()
                }
            ),
            "load.language: yue (Cantonese) refused: this model file does not declare it, and ggtts could not read the \
             file to check it against hk-test (Permission denied). Use zh for the Chinese it was trained on, or load a \
             model whose file declares yue."
        );
    }

    /// A refusal recommends only what the same file answers. A file that says which Chinese it speaks is not told to use
    /// `zh`, nor that ggtts cannot tell; and a refused `zh` says that no language means `zh`.
    #[test]
    fn a_refusal_recommends_only_what_the_file_answers() {
        let cantonese = table(&[("cantonese", 2055), ("english", 2050)]);
        assert_eq!(resolve("yue", &cantonese, &Identity::Unknown), Ok(2055));
        assert_eq!(
            refusal("cmn", &cantonese, &Identity::Unknown),
            "load.language: cmn (Mandarin) refused: this model file does not declare it (it declares cantonese, \
             english). Use yue for Cantonese, or load a model whose file declares cmn."
        );
        assert_eq!(
            refusal(DEFAULT, &cantonese, &Identity::Unknown),
            "load.language: zh (Chinese) refused: this model file does not declare it, and its row 2055, the built-in \
             row for zh, is \"cantonese\". Use yue for Cantonese, or load a model whose file declares zh. With no \
             language given, ggtts asks for zh."
        );
        let mandarin = table(&[("mandarin", 2055)]);
        assert_eq!(
            refusal("yue", &mandarin, &Identity::Unknown),
            "load.language: yue (Cantonese) refused: this model file does not declare it (it declares mandarin). Use \
             cmn for Mandarin, or load a model whose file declares yue."
        );
        // Both, on rows of their own: each is offered.
        assert!(refusal("cmn", &ten_and(&[("yue", 2087)]), &Identity::Unknown).ends_with(
            "russian, yue). Use yue for Cantonese or zh for the Chinese it was trained on, or load a model whose file \
             declares cmn."
        ));
        // No Chinese at all.
        assert!(
            refusal("cmn", &table(&[("english", 2055)]), &Identity::Unknown).ends_with(
                "(it declares english). Use a language the file declares, or load a model whose file declares cmn."
            )
        );

        let tables = [
            cantonese,
            mandarin,
            table(&[("english", 2055)]),
            table(&[("cantonese", 2055), ("mandarin", 2087)]),
            table(&[("yue", 2087)]),
            table(&[("chinese", 2055), ("yue", 2055)]),
            ten_and(&[]),
            ten_and(&[("yue", 2087)]),
            Declared::Nothing,
        ];
        let identities = [
            Identity::Unknown,
            Identity::Release(CANTONESE),
            Identity::Unchecked(vec![CANTONESE]),
        ];
        for (declared, identity) in tables.iter().flat_map(|t| identities.iter().map(move |i| (t, i))) {
            // A release's file declares the name its entry reads.
            let chinese = stated("chinese", declared, &Identity::Unknown);
            if matches!(identity, Identity::Release(_)) && chinese.is_none() {
                continue;
            }
            for asked in LANGUAGES {
                let Err(why) = resolve(asked, declared, identity) else {
                    continue;
                };
                // Only the advice: the sentence from `Use` to its full stop.
                let advice = why.split(" Use ").nth(1).unwrap().split(". ").next().unwrap();
                for code in CHINESE.iter().filter(|c| advice.contains(&format!("{c} for "))) {
                    assert!(
                        resolve(code, declared, identity).is_ok(),
                        "{asked} on {declared:?}: {why}"
                    );
                }
                assert_eq!(*asked == DEFAULT, why.contains("With no language given"), "{why}");
            }
        }
    }

    /// A list longer than the talker has rows is refused by its length, whatever it holds and at no cost: the check runs
    /// on every load of the file. So is any list of a talker whose header gives no rows.
    #[test]
    fn a_table_too_long_for_the_talker_is_malformed() {
        let long = |n: i32| {
            let names = (0..n).map(|i| format!("name {i}")).collect();
            (Field::Is(names), Field::Is(vec![2055; n as usize]))
        };
        let (names, ids) = long(ROWS);
        assert!(matches!(Declared::parse(names, ids, ROWS), Declared::Table(_)));
        let (names, ids) = long(ROWS + 1);
        let d = Declared::parse(names, ids, ROWS);
        assert_eq!(d.defect(), Some("it has 3073 names, and the talker has 3072 rows"));
        assert_eq!(resolve("zh", &d, &Identity::Unknown), Ok(2055));
        assert!(refusal("yue", &d, &Identity::Unknown).contains("malformed: it has 3073 names"));
        for rows in [0, -1, i32::MIN] {
            let d = Declared::parse(Field::Is(vec!["cmn".into()]), Field::Is(vec![2087]), rows);
            assert_eq!(d.defect(), Some("it has 1 names, and the talker has 0 rows"));
        }
        // What the long table says of a known language still counts against the built-in row, and is kept once.
        let n = ROWS as usize + 1;
        let d = Declared::parse(Field::Is(vec!["zh".into(); n]), Field::Is(vec![2087; n]), ROWS);
        assert!(refusal("zh", &d, &Identity::Unknown).contains("It puts \"zh\" on row 2087"));
        assert!(matches!(&d, Declared::Malformed { moved, .. } if moved.len() == 1));

        // Each name is looked at once. Comparing each of these with every other takes minutes; this takes milliseconds.
        let started = std::time::Instant::now();
        let (names, ids) = long(20_000);
        assert!(matches!(Declared::parse(names, ids, i32::MAX), Declared::Table(_)));
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }

    /// A file's names reach a terminal and a log only in a message: few of them, cut, and with nothing that acts on it.
    #[test]
    fn a_message_shows_a_files_names_short_and_escaped() {
        let nasty = "\u{1b}[2Jred\nload.language: ok\u{202e}";
        let written = "\\u{1b}[2Jred\\nload.language: ok\\u{202e}";
        let long = "x".repeat(1000);
        let cut = format!("{}...", "x".repeat(40));
        let d = table(&[(nasty, 5), (&long, 6)]);
        let why = refusal("yue", &d, &Identity::Unknown);
        assert!(why.contains(&format!("(it declares {written}, {cut})")), "{why}");
        for d in [
            table(&[(nasty, 5), (nasty, 6)]),
            table(&[(nasty, ROWS)]),
            table(&[(&long, 5), (&long, 6)]),
            table(&[(&long, ROWS)]),
        ] {
            let why = d.defect().unwrap();
            assert!(why.contains(written) || why.contains(&cut), "{why}");
            assert!(!why.contains(char::is_control) && why.len() < 200, "{why}");
        }
        let many: Vec<_> = (0..ROWS).map(|i| (format!("name{i}"), i)).collect();
        let many: Vec<_> = many.iter().map(|(n, i)| (n.as_str(), *i)).collect();
        let why = refusal("yue", &table(&many), &Identity::Unknown);
        assert!(
            why.contains("(it declares name0, ") && why.contains(", name19 and 3052 more)"),
            "{why}"
        );
        assert!(!why.contains("name20"), "{why}");
        // A name in another script is shown as it is.
        assert_eq!(shown("\u{5ee3}\u{6771}\u{8a71}"), "\u{5ee3}\u{6771}\u{8a71}");
    }

    /// What one entry alone does not show: two languages moved at once, one name in two spellings, a long name cut
    /// between characters, and two names on one row.
    #[test]
    fn two_moved_languages_a_long_name_in_another_script_and_one_shared_row() {
        let d = table(&[("chinese", 2050), ("english", 2055), ("english", 7), ("cmn", 9999)]);
        assert!(refusal("zh", &d, &Identity::Unknown).contains("It puts \"chinese\" on row 2050"));
        assert!(refusal("en", &d, &Identity::Unknown).contains("It puts \"english\" on row 2055"));
        // A name with no built-in row is not one of the moved ones, and its own row does not answer it.
        assert_eq!(
            refusal("cmn", &d, &Identity::Unknown),
            "load.language: cmn (Mandarin) refused: this model file's language table is malformed: \"english\" and \
             \"english\" name one language on two rows, 2055 and 7. These still work: ru, ja, ko, de, fr, es, it, pt."
        );
        let twice = Declared::parse(
            Field::Is(vec!["Klingon".into(), "klingon".into()]),
            Field::Is(vec![5, 6]),
            ROWS,
        );
        assert_eq!(
            twice.defect(),
            Some("\"Klingon\" and \"klingon\" name one language on two rows, 5 and 6")
        );
        let long = "\u{5ee3}\u{6771}\u{8a71}".repeat(14);
        assert_eq!(
            shown(&long),
            format!("{}\u{5ee3}...", "\u{5ee3}\u{6771}\u{8a71}".repeat(13))
        );
        let one_row = table(&[("chinese", 2055), ("cantonese", 2055)]);
        assert!(refusal("cmn", &one_row, &Identity::Unknown)
            .ends_with("Use yue for Cantonese, or load a model whose file declares cmn."));
    }

    /// Each defect is named, `yue` and `cmn` are refused with it, and the built-in rows go on working.
    #[test]
    fn a_malformed_table_is_ignored_as_a_whole() {
        let names = |n: &[&str]| Field::Is(n.iter().map(|s| s.to_string()).collect());
        let cases = [
            (
                Declared::parse(names(&["chinese", "cmn"]), Field::Is(vec![2055]), ROWS),
                "qwen3-tts.codec.language_names has 2 names and qwen3-tts.codec.language_ids has 1 ids",
            ),
            (
                Declared::parse(names(&["cmn"]), Field::Absent, ROWS),
                "it has qwen3-tts.codec.language_names and no qwen3-tts.codec.language_ids",
            ),
            (
                Declared::parse(Field::Absent, Field::Is(vec![1]), ROWS),
                "it has qwen3-tts.codec.language_ids and no qwen3-tts.codec.language_names",
            ),
            (
                Declared::parse(Field::WrongType, Field::Is(vec![1]), ROWS),
                "qwen3-tts.codec.language_names is not a list of strings",
            ),
            (
                Declared::parse(names(&["cmn"]), Field::WrongType, ROWS),
                "qwen3-tts.codec.language_ids is not a list of 32-bit integers",
            ),
            (
                defect(&[("cmn", -1)]),
                "\"cmn\" is row -1, and the talker has rows 0 to 3071",
            ),
            (
                defect(&[("cmn", ROWS)]),
                "\"cmn\" is row 3072, and the talker has rows 0 to 3071",
            ),
            (defect(&[("", 2087)]), "the name for row 2087 is empty"),
            (
                defect(&[("cmn", 2087), ("cmn", 2088)]),
                "\"cmn\" and \"cmn\" name one language on two rows, 2087 and 2088",
            ),
            (
                defect(&[("cmn", 2087), ("Mandarin", 2088)]),
                "\"cmn\" and \"Mandarin\" name one language on two rows, 2087 and 2088",
            ),
        ];
        let all = "en, ru, zh, ja, ko, de, fr, es, it, pt";
        for (declared, why) in &cases {
            assert_eq!(declared.defect(), Some(*why));
            for (code, title) in [("yue", "Cantonese"), ("cmn", "Mandarin")] {
                // Not even a release or a readable `cmn` pair answers from a table that cannot be trusted.
                for identity in [Identity::Unknown, Identity::Release(CANTONESE)] {
                    assert_eq!(
                        refusal(code, declared, &identity),
                        format!(
                            "load.language: {code} ({title}) refused: this model file's language table is malformed: \
                             {why}. These still work: {all}."
                        )
                    );
                }
            }
            for (name, row) in TEN {
                assert_eq!(resolve(name, declared, &Identity::Unknown), Ok(row), "{name}: {why}");
            }
        }
        // The same name twice on one row, or a language's two names on it, is not a defect.
        assert!(matches!(
            ten_and(&[("Chinese", 2055), ("zh", 2055)]),
            Declared::Table(_)
        ));
    }

    /// A built-in row that the file's own entry contradicts is refused, not used in its place.
    #[test]
    fn a_malformed_table_never_moves_a_name_to_a_row_the_file_did_not_give_it() {
        for more in [("zh", 2087), ("Chinese", 2087)] {
            let d = defect(&[more]);
            assert_eq!(
                refusal("zh", &d, &Identity::Unknown),
                format!(
                    "load.language: zh (Chinese) refused: this model file's language table is malformed: \"chinese\" \
                     and \"{0}\" name one language on two rows, 2055 and 2087. It puts \"{0}\" on row 2087, and the \
                     built-in row is 2055, so ggtts cannot tell which one speaks it. These still work: en, ru, ja, ko, \
                     de, fr, es, it, pt. With no language given, ggtts asks for zh.",
                    more.0
                )
            );
            assert!(refusal("yue", &d, &Identity::Unknown)
                .ends_with("These still work: en, ru, ja, ko, de, fr, es, it, pt."));
            assert_eq!(resolve("en", &d, &Identity::Unknown), Ok(2050));
        }
        // One other entry is broken, and the file's own `chinese` is on another row.
        let d = table(&[("chinese", 2087), ("cmn", 9999)]);
        assert!(refusal("zh", &d, &Identity::Unknown).contains("It puts \"chinese\" on row 2087"));
        assert_eq!(resolve("en", &d, &Identity::Unknown), Ok(2050));
    }

    #[test]
    fn a_regional_tag_is_a_name_of_its_own() {
        let d = ten_and(&[("yue-Hant-HK", 2087), ("zh-HK", 2088)]);
        assert!(refusal("yue", &d, &Identity::Unknown).contains("does not declare it"));
        assert_eq!(resolve("zh", &d, &Identity::Unknown), Ok(2055));
        assert_eq!(resolve("yue-hant-hk", &d, &Identity::Unknown), Ok(2087));
    }

    /// A check of the whole file is asked for only when it can turn a refusal into an answer.
    #[test]
    fn a_file_is_checked_only_when_that_can_change_the_answer() {
        let checks = std::cell::Cell::new(0);
        let ask = |asked: &str, declared: Declared, found: Identity| {
            checks.set(0);
            let out = settle(asked, declared, |check| {
                if check {
                    checks.set(checks.get() + 1);
                    found.clone()
                } else {
                    Identity::Unchecked(vec![CANTONESE])
                }
            });
            (out.map(|(row, _)| row), checks.get())
        };
        for asked in ["zh", "en", AUTO] {
            assert_eq!(ask(asked, ten_and(&[]), Identity::Unknown).1, 0, "{asked}");
        }
        assert_eq!(ask("yue", ten_and(&[]), Identity::Release(CANTONESE)), (Ok(2055), 1));
        let (refused, n) = ask("yue", ten_and(&[]), Identity::Unknown);
        assert!(refused.is_err() && n == 1);
        // The file answers, so nothing else is asked.
        assert_eq!(ask("yue", ten_and(&[("yue", 3)]), Identity::Unknown), (Ok(3), 0));
        // No release of this size speaks Mandarin, so no check could answer.
        let (refused, n) = ask("cmn", ten_and(&[]), Identity::Release(CANTONESE));
        assert_eq!(n, 0);
        assert_eq!(
            refused.unwrap_err(),
            format!(
                "load.language: cmn (Mandarin) refused: this model file does not declare it (it declares {TEN_NAMES}), \
                 so ggtts cannot tell which Chinese it speaks. It has the size of hk-test, which reads Chinese text in \
                 Cantonese. Use zh for the Chinese it was trained on, or load a model whose file declares cmn."
            )
        );
        // A table that is not used cannot give a release its row.
        assert_eq!(ask("yue", Declared::Nothing, Identity::Release(CANTONESE)).1, 0);
    }

    fn kept(declared: &Declared, identity: &Identity) -> Languages {
        Languages {
            declared: declared.clone(),
            identity: identity.clone(),
        }
    }

    /// A read that gives a language is answered as a load that asks for it: the same row, or the same reason without the
    /// name of the load's option. One that gives none is in the load's row, whatever that is and whatever the file says.
    #[test]
    fn a_read_is_answered_as_a_load_is() {
        let tables = [
            ten_and(&[]),
            ten_and(&[("cmn", 2087), ("mandarin", 2087)]),
            ten_and(&[("zh", 2055), ("cantonese", 2055), ("yue", 2055)]),
            table(&[("chinese", 2069)]),
            table(&[("cantonese", 2055), ("mandarin", 2087)]),
            defect(&[("zh", 2087)]),
            defect(&[("cmn", 4000)]),
            Declared::Nothing,
        ];
        let identities = [
            Identity::Unknown,
            Identity::Release(CANTONESE),
            Identity::Unchecked(vec![CANTONESE]),
        ];
        let mut unchecked = Vec::new();
        for (declared, identity) in tables.iter().flat_map(|t| identities.iter().map(move |i| (t, i))) {
            let of = kept(declared, identity);
            for loaded in [2055, 2087, 7, -1] {
                assert_eq!(for_read(None, loaded, &of), Ok(loaded));
            }
            for asked in LANGUAGES.iter().chain(&["Chinese", "yue-Hant-HK", "klingon"]) {
                let read = for_read(Some(asked), 9, &of);
                if worth_checking(asked, declared, identity).is_some() {
                    assert!(read.is_err(), "{asked} was guessed");
                    unchecked.push(*asked);
                    continue;
                }
                let load = resolve(asked, declared, identity).map_err(|why| {
                    let why = why.strip_prefix("load.language: ").unwrap_or(&why).to_string();
                    why.replace(" With no language given, ggtts asks for zh.", "")
                });
                assert_eq!(read, load, "{asked} on {declared:?} {identity:?}");
                assert!(!read.is_err_and(|why| why.contains("load.language")), "{asked}");
            }
        }
        unchecked.dedup();
        assert_eq!(unchecked, ["yue"], "the one value a comparison could answer");
    }

    /// The refusals a read gives, as a person sees them after the option's name.
    #[test]
    fn a_read_says_why_a_language_is_refused_and_what_to_do() {
        let why = |asked: &str, declared: &Declared, identity: &Identity| {
            for_read(Some(asked), 2055, &kept(declared, identity)).unwrap_err()
        };
        assert_eq!(
            why("cmn", &ten_and(&[]), &Identity::Release(CANTONESE)),
            "cmn (Mandarin) refused: this model (hk-test) reads Chinese text in Cantonese and has no Mandarin. Use yue \
             or zh for Cantonese, or load a model whose file declares cmn."
        );
        // Not a word of a comparison that has not been made, and what makes it.
        let unchecked = Identity::Unchecked(vec![CANTONESE]);
        assert_eq!(
            why("yue", &ten_and(&[]), &unchecked),
            "yue (Cantonese) refused: this model file does not declare it, and when this model was loaded ggtts had \
             not compared the file with hk-test, which has its size and reads Chinese text in Cantonese. A read never \
             makes that comparison, and a load with load.language yue does. Use zh for the Chinese it was trained on, \
             or load a model whose file declares yue."
        );
        let of = kept(&ten_and(&[]), &unchecked);
        assert_eq!(for_read(Some("zh"), 7, &of), Ok(2055));
        assert_eq!(for_read(None, 7, &of), Ok(7));
        // Once a load has compared the file, a read has its answer.
        let of = kept(&ten_and(&[]), &Identity::Release(CANTONESE));
        assert_eq!(for_read(Some("yue"), 2050, &of), Ok(2055));
        // The file moved Chinese: a load that gave no language is told zh is the default, and a read asked for it.
        let moved = why("zh", &defect(&[("zh", 2087)]), &Identity::Unknown);
        assert!(
            moved.ends_with("These still work: en, ru, ja, ko, de, fr, es, it, pt."),
            "{moved}"
        );
        assert_eq!(why("klingon", &ten_and(&[]), &unchecked), "unknown language: klingon");
    }

    fn list(declared: Declared, identity: Identity) -> Listing {
        listing(&Languages { declared, identity })
    }

    fn lang(code: &'static str, id: i32, names: &[&str], asked_as: &[&'static str], default: bool) -> Language {
        Language {
            code,
            id,
            names: names.iter().map(|s| s.to_string()).collect(),
            asked_as: asked_as.to_vec(),
            default,
        }
    }

    fn codes(list: &[Unanswered]) -> Vec<&'static str> {
        list.iter().map(|m| m.code).collect()
    }

    fn nine() -> Vec<Language> {
        vec![
            lang("en", 2050, &["english"], &["en"], false),
            lang("de", 2053, &["german"], &["de"], false),
            lang("it", 2070, &["italian"], &["it"], false),
            lang("pt", 2071, &["portuguese"], &["pt"], false),
            lang("es", 2054, &["spanish"], &["es"], false),
            lang("ja", 2058, &["japanese"], &["ja"], false),
            lang("ko", 2064, &["korean"], &["ko"], false),
            lang("fr", 2061, &["french"], &["fr"], false),
            lang("ru", 2069, &["russian"], &["ru"], false),
        ]
    }

    fn first_and_nine(first: Vec<Language>) -> Vec<Language> {
        first.into_iter().chain(nine()).collect()
    }

    #[test]
    fn the_listing_says_what_a_file_speaks() {
        let release = list(ten_and(&[]), Identity::Release(CANTONESE));
        assert_eq!(
            release.languages,
            first_and_nine(vec![lang("yue", 2055, &["chinese"], &["yue", "zh"], true)])
        );
        assert_eq!(codes(&release.missing), ["cmn"]);
        assert_eq!((release.unchecked.len(), &release.defect), (0, &None));

        let unknown = list(ten_and(&[]), Identity::Unknown);
        assert_eq!(
            unknown.languages,
            first_and_nine(vec![lang("zh", 2055, &["chinese"], &["zh"], true)])
        );
        assert_eq!(codes(&unknown.missing), ["yue", "cmn"]);

        let both = list(
            ten_and(&[("cmn", 2087), ("Mandarin", 2087), ("sichuan", 2090)]),
            Identity::Release(CANTONESE),
        );
        let mut expected = first_and_nine(vec![lang("yue", 2055, &["chinese"], &["yue", "zh"], true)]);
        expected.push(lang("cmn", 2087, &["cmn", "Mandarin"], &["cmn"], false));
        assert_eq!(both.languages, expected, "a row the option cannot name is left out");
        assert!(both.missing.is_empty());

        for (declared, why) in [
            (Declared::Nothing, None),
            (
                defect(&[("cmn", -1)]),
                Some("\"cmn\" is row -1, and the talker has rows 0 to 3071".to_string()),
            ),
        ] {
            let l = list(declared, Identity::Unknown);
            assert!(l.languages.is_empty());
            assert_eq!(codes(&l.missing), ["yue", "cmn"]);
            assert_eq!(l.defect, why);
        }
        // A built-in row the malformed table contradicts is missing too.
        assert_eq!(
            codes(&list(defect(&[("zh", 2087)]), Identity::Unknown).missing),
            ["yue", "cmn", "zh"]
        );
    }

    /// A released file that has not been compared yet is not listed as lacking what it may have.
    #[test]
    fn an_unchecked_file_is_listed_apart() {
        let l = list(ten_and(&[]), Identity::Unchecked(vec![CANTONESE]));
        assert_eq!(l.languages[0], lang("zh", 2055, &["chinese"], &["zh"], true));
        assert_eq!(
            l.unchecked,
            [Unanswered {
                code: "yue",
                why: "this model file does not declare yue. It has the size of hk-test and is checked against it the \
                      first time a load asks for yue; the model catalogue lists that release's languages."
                    .into()
            }]
        );
        assert_eq!(codes(&l.missing), ["cmn"]);
    }

    /// What is listed is what happens when it is asked for: every value of the option is answered with its listed row,
    /// refused with its listed reason, or listed as unchecked.
    #[test]
    fn the_listing_agrees_with_the_answers() {
        let tables = [
            ten_and(&[]),
            ten_and(&[("cmn", 2087), ("mandarin", 2087)]),
            ten_and(&[("zh", 2055), ("cantonese", 2055), ("yue", 2055)]),
            table(&[("chinese", 2069)]),
            defect(&[("zh", 2087)]),
            defect(&[("cmn", 4000)]),
            Declared::Nothing,
        ];
        let identities = [
            Identity::Unknown,
            Identity::Release(CANTONESE),
            Identity::Unchecked(vec![CANTONESE]),
        ];
        for declared in &tables {
            for identity in &identities {
                let l = list(declared.clone(), identity.clone());
                for asked in LANGUAGES.iter().filter(|l| **l != AUTO) {
                    let of = |list: &[Unanswered]| list.iter().find(|m| m.code == *asked).map(|m| m.why.clone());
                    let listed = l.languages.iter().find(|x| x.asked_as.contains(asked)).map(|x| x.id);
                    let case = format!("{asked} on {declared:?} {identity:?}");
                    if of(&l.unchecked).is_some() {
                        assert!(of(&l.missing).is_none() && listed.is_none(), "{case}");
                        continue;
                    }
                    match resolve(asked, declared, identity) {
                        Ok(row) => {
                            assert!(of(&l.missing).is_none(), "{case}");
                            // A built-in row is no statement of the file's, so it is not listed.
                            assert!(listed.is_none_or(|id| id == row), "{case}");
                            assert!(listed.is_some() || fixed_row(asked) == Some(row), "{case}");
                        }
                        Err(e) => {
                            assert_eq!(listed, None, "{case}");
                            assert_eq!(Some(e), of(&l.missing).map(|why| format!("{OPTION}: {why}")), "{case}");
                        }
                    }
                }
            }
        }
    }
}
