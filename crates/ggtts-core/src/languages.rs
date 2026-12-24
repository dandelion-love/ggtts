//! What a language name means on a loaded model: the names `load.language` takes, the model file's own table of
//! names and rows, and the rule that picks one row or refuses.
//!
//! A talker is told its language by a row of its codec embedding. The file may say which row speaks which language
//! ([`NAMES_KEY`] and [`IDS_KEY`]), and that statement wins. A name the file lacks falls back to a built-in row for the
//! ten names that have always had one ([`fixed_row`]). `yue` (Cantonese) and `cmn` (Mandarin) have none: they are
//! answered by the file, or by what is known about a released file ([`Identity`]), and refused otherwise. A `chinese`
//! row alone does not say which Chinese it speaks, so nothing here ever guesses.
//!
//! No engine type and no file is read here: [`Declared::parse`] takes the two lists, [`settle`] picks the row, and
//! [`listing`] says what a loaded model speaks, and why it lacks the rest.

use crate::options::LANGUAGES;

/// The GGUF key of the languages' names: a list of strings.
pub const NAMES_KEY: &str = "qwen3-tts.codec.language_names";
/// The GGUF key of the languages' rows, in the order of [`NAMES_KEY`]: a list of 32-bit integers.
pub const IDS_KEY: &str = "qwen3-tts.codec.language_ids";

/// The option every refusal here is about. An engine error for a refused language starts with it and a colon, so a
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
    /// The table cannot be trusted, and why. None of its pairs is used. `entries` holds them where the two lists have
    /// one length, to see whether a built-in row disagrees with the file.
    Malformed {
        defect: String,
        entries: Vec<Entry>,
    },
    Table(Vec<Entry>),
}

impl Declared {
    /// The table of a file whose talker has `rows` rows.
    pub fn parse(names: Field<String>, ids: Field<i32>, rows: i32) -> Declared {
        let malformed = |defect: String| Declared::Malformed {
            defect,
            entries: Vec::new(),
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
            Some(defect) => Declared::Malformed { defect, entries },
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

/// The first thing wrong with a table whose lists have one length. The same name twice on one row is harmless.
fn defect_in(entries: &[Entry], rows: i32) -> Option<String> {
    for (i, e) in entries.iter().enumerate() {
        if e.name.trim().is_empty() {
            return Some(format!("the name for row {} is empty", e.row));
        }
        if !(0..rows).contains(&e.row) {
            return Some(format!(
                "\"{}\" is row {}, and the talker has rows 0 to {}",
                e.name,
                e.row,
                rows - 1
            ));
        }
        let same = |o: &&Entry| {
            o.name.to_lowercase() == e.name.to_lowercase()
                || o.code().zip(e.code()).is_some_and(|(a, b)| a.code == b.code)
        };
        if let Some(o) = entries[..i].iter().filter(same).find(|o| o.row != e.row) {
            return Some(format!(
                "\"{}\" and \"{}\" name one language on two rows, {} and {}",
                o.name, e.name, o.row, e.row
            ));
        }
    }
    None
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

/// The row `asked` prompts with, or the sentence to refuse it with. `asked` is a value of `load.language` (a Rust
/// caller may also give a long name, or any name the file declares). In order: the file's own table, what is known
/// about the release, the built-in row.
pub fn resolve(asked: &str, declared: &Declared, identity: &Identity) -> Result<i32, String> {
    if asked == AUTO {
        return Ok(-1);
    }
    let code = code_of(asked);
    if let Declared::Table(entries) = declared {
        let named = |name: &str| entries.iter().find(|e| e.is(name)).map(|e| e.row);
        let row = named(asked).or_else(|| code.and_then(|c| named(c.code).or_else(|| named(c.name))));
        if let Some(row) = row {
            return Ok(row);
        }
        if let (Identity::Release(known), Some(c)) = (identity, code) {
            if let Some(name) = known.name_for(c.code) {
                return resolve(name, declared, &Identity::Unknown);
            }
        }
    }
    let Some(c) = code else {
        return Err(format!("unknown language: {asked}"));
    };
    let refused = |why: String| Err(format!("{OPTION}: {} ({}) refused: {why}", c.code, c.title));
    let load_another = format!("load a model whose file declares {}", c.code);
    match (declared, c.fixed) {
        (Declared::Malformed { defect, entries }, fixed) => {
            let own = entries
                .iter()
                .find(|e| e.code().is_some_and(|o| o.code == c.code) && fixed.is_some_and(|row| row != e.row));
            match (fixed, own) {
                (Some(row), None) => Ok(row),
                (Some(row), Some(own)) => refused(format!(
                    "this model file's language table is malformed: {defect}. It puts \"{}\" on row {}, and the \
                     built-in row is {row}, so ggtts cannot tell which one speaks it.{}",
                    own.name,
                    own.row,
                    still_working(declared)
                )),
                (None, _) => refused(format!(
                    "this model file's language table is malformed: {defect}.{}",
                    still_working(declared)
                )),
            }
        }
        (Declared::Nothing, Some(row)) => Ok(row),
        (Declared::Nothing, None) => refused(format!(
            "this model file has no language table ({NAMES_KEY}), so ggtts cannot tell which Chinese it speaks. Use \
             zh for the Chinese it was trained on, or {load_another}."
        )),
        (Declared::Table(entries), Some(row)) => {
            // The built-in row is only a guess about this file. Where the file gives that row to another language, the
            // guess is wrong.
            match entries.iter().find(|e| e.row == row && e.code().is_some()) {
                None => Ok(row),
                Some(other) => refused(format!(
                    "this model file does not declare it, and its row {row}, the built-in row for {}, is \"{}\". Use \
                     a language the file declares, or {load_another}.",
                    c.code, other.name
                )),
            }
        }
        (Declared::Table(entries), None) => {
            let names = entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ");
            let undeclared = format!("this model file does not declare it (it declares {names})");
            let trained_on = format!("Use zh for the Chinese it was trained on, or {load_another}.");
            match identity {
                Identity::Release(known) if known.reads.iter().any(|(k, _)| *k == "yue") => refused(format!(
                    "this model ({}) reads Chinese text in Cantonese and has no {}. Use yue or zh for Cantonese, or \
                     {load_another}.",
                    known.model, c.title
                )),
                Identity::Unreadable { like, why } => refused(format!(
                    "this model file does not declare it, and ggtts could not read the file to check it against {} \
                     ({why}). {trained_on}",
                    models(like)
                )),
                Identity::Unchecked(like) => refused(format!(
                    "{undeclared}, so ggtts cannot tell which Chinese it speaks. It has the size of {}, which reads \
                     Chinese text in Cantonese. {trained_on}",
                    models(like)
                )),
                Identity::Release(_) | Identity::Unknown => refused(format!(
                    "{undeclared}, so ggtts cannot tell which Chinese it speaks. {trained_on}"
                )),
            }
        }
    }
}

/// ` These still work: ...`, for a file whose table is malformed: the built-in rows the table does not contradict.
fn still_working(declared: &Declared) -> String {
    let Declared::Malformed { entries, .. } = declared else {
        return String::new();
    };
    let works = |c: &&Code| {
        c.fixed.is_some_and(|row| {
            !entries
                .iter()
                .any(|e| e.row != row && e.code().is_some_and(|o| o.code == c.code))
        })
    };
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
                         the first time {l} is asked for; the model catalogue lists that release's languages."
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
                     de, fr, es, it, pt.",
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
                      first time yue is asked for; the model catalogue lists that release's languages."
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
