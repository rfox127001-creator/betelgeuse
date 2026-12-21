//! Fixed translations, one `english = فارسی` per line, so a term reads the same in the whole book.

pub const OLD_DEFAULT: &str = "\
container = کانتینر
pod = پاد
cluster = خوشه
kubernetes = کوبرنتیز
kernel = کرنل
namespace = فضای نام (namespace)
node = نود
liveness probe = پروب زنده‌بودن (liveness probe)
readiness probe = پروب آمادگی (readiness probe)
startup probe = پروب شروع (startup probe)
probe = پروب
application = برنامه
memory leak = نشت حافظه
infinite loop = حلقهٔ بی‌پایان
deadlock = بن‌بست
thread = ترد
goroutine = گوروتین
pointer = اشاره‌گر
string = رشته
integer overflow = سرریز عدد صحیح
integer literal = عدد صحیح نوشته‌شده در کد
octal = مبنای ۸
underscore = زیرخط (_)
exit code = کد خروج
endpoint = نقطهٔ پایانی (endpoint)
";

// Keep the exact shipped text available for saved settings.
macro_rules! glossary {
    ($shell:literal, $buffer:literal) => {
        concat!(
            "\
container = کانتینر
pod = پاد
cluster = خوشه
kubernetes = کوبرنتیز
kernel = کرنل
namespace = فضای نام (namespace)
node = نود
liveness probe = پروب زنده‌بودن (liveness probe)
readiness probe = پروب آمادگی (readiness probe)
startup probe = پروب شروع (startup probe)
probe = پروب
application = برنامه
memory leak = نشت حافظه
infinite loop = حلقهٔ بی‌پایان
deadlock = بن‌بست
thread = ترد
goroutine = گوروتین
pointer = اشاره‌گر
string = رشته
integer overflow = سرریز عدد صحیح
integer literal = عدد صحیح نوشته‌شده در کد
octal = مبنای ۸
underscore = زیرخط (_)
exit code = کد خروج
endpoint = نقطهٔ پایانی (endpoint)
Linux = Linux
GRUB = GRUB
Ubuntu = Ubuntu
Debian = Debian
Rust = Rust
Cargo = Cargo
Unix = Unix
Bash = Bash
operating system = سیستم‌عامل
distribution = توزیع
boot loader = بوت‌لودر
bootloader = بوت‌لودر
boot partition = پارتیشن بوت
partition table = جدول پارتیشن‌ها
disk partition = پارتیشن دیسک
flash drive = فلش‌درایو
hard drive = هارددیسک
solid-state drive = درایو حالت‌جامد
device driver = درایور دستگاه
driver = درایور
firmware = سفت‌افزار
file system = سیستم فایل
filesystem = سیستم فایل
mount point = نقطهٔ اتصال
mount option = گزینهٔ مانت
directory = دایرکتوری
directories = دایرکتوری‌ها
home directory = دایرکتوری خانگی
home directories = دایرکتوری‌های خانگی
root directory = دایرکتوری ریشه
working directory = دایرکتوری کاری
symbolic link = لینک نمادین
hard link = لینک سخت
file descriptor = توصیفگر فایل
file permission = مجوز فایل
executable file = فایل اجرایی
configuration file = فایل پیکربندی
",
            $shell,
            "\
shell script = اسکریپت شل
command line = خط فرمان
command-line option = گزینهٔ خط فرمان
environment variable = متغیر محیطی
standard input = ورودی استاندارد
standard output = خروجی استاندارد
standard error = خروجی خطای استاندارد
superuser = کاربر ارشد
root user = کاربر ریشه
user ID = شناسهٔ کاربر
group ID = شناسهٔ گروه
process ID = شناسهٔ فرایند
system call = فراخوانی سیستمی
shared library = کتابخانهٔ اشتراکی
shared libraries = کتابخانه‌های اشتراکی
command-line argument = آرگومان خط فرمان
kernel module = ماژول کرنل
user space = فضای کاربر
kernel space = فضای کرنل
virtual memory = حافظهٔ مجازی
swap space = فضای سواپ
package manager = مدیر بسته
network interface = رابط شبکه
IP address = آدرس IP
IP addresses = آدرس‌های IP
source code = کد منبع
open source = متن‌باز
open-source = متن‌باز
library = کتابخانه
libraries = کتابخانه‌ها
compiler = کامپایلر
compilation = کامپایل
compile time = زمان کامپایل
compile-time error = خطای زمان کامپایل
runtime error = خطای زمان اجرا
syntax error = خطای نحوی
crate = کریت
macro = ماکرو
macro call = فراخوانی ماکرو
function call = فراخوانی تابع
blanket implementation = پیاده‌سازی فراگیر
trait bound = قید تریت
trait object = شیء تریت
ownership = مالکیت
borrowing = قرض‌گیری
borrow checker = بررسی‌کنندهٔ قرض‌گیری
mutable reference = ارجاع تغییرپذیر
immutable reference = ارجاع تغییرناپذیر
dangling pointer = اشاره‌گر معلق
null pointer = اشاره‌گر تهی
raw pointer = اشاره‌گر خام
smart pointer = اشاره‌گر هوشمند
memory safety = ایمنی حافظه
memory allocation = تخصیص حافظه
stack overflow = سرریز پشته
",
            $buffer,
            "\
garbage collector = زباله‌روب
type inference = استنتاج نوع
data type = نوع داده
string literal = لیترال رشته‌ای
pattern matching = تطبیق الگو
concurrency = هم‌روندی
parallelism = موازی‌سازی
race condition = وضعیت رقابتی
data race = رقابت داده‌ای
mutex = قفل انحصاری
unit test = آزمون واحد
integration test = آزمون یکپارچه‌سازی
[rust]
future = فیوچر (Future)
trait = تریت
lifetime = طول عمر
slice = برش
closure = بستار
vector = بردار
iterator = تکرارگر
poll method = متد poll
panic macro = ماکروی panic
match expression = عبارت match
match arm = شاخهٔ match
move closure = بستار move
[linux]
wildcard = نویسهٔ جایگزین
pathname = نام مسیر
shell prompt = اعلان شل
pipeline = خط لوله
daemon = فرایند پس‌زمینه
inode = آی‌نود
regular file = فایل عادی
hidden file = فایل مخفی
root filesystem = سیستم فایل ریشه
[math]
derivative = مشتق
differentiation = مشتق‌گیری
partial derivative = مشتق جزئی
limit = حد
function = تابع
integral = انتگرال
integration = انتگرال‌گیری
set = مجموعه
subset = زیرمجموعه
proof = اثبات
theorem = قضیه
equation = معادله
polynomial = چندجمله‌ای
coefficient = ضریب
variable = متغیر
intersection = اشتراک
union = اجتماع
empty set = مجموعهٔ تهی
cardinality = تعداد اعضا
"
        )
    };
}

pub const DEFAULT_060: &str = glossary!("shell = شل\n", "");
pub const DEFAULT: &str = glossary!("", "buffer overflow = سرریز بافر\n");

fn header(line: &str) -> Option<&str> {
    Some(line.trim().strip_prefix('[')?.strip_suffix(']')?.trim())
}

// Prefer an explicit topic name to an indirect clue. Break ties in glossary order.
fn topic<'a>(entries: &'a str, context: &str) -> Option<&'a str> {
    let names: Vec<_> = entries.lines().filter_map(header).collect();
    if names.is_empty() {
        return None;
    }
    let words: Vec<_> = context.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |key: &str| words.iter().any(|word| word.eq_ignore_ascii_case(key));
    names.iter().copied().find(|name| has(name)).or_else(|| {
        names
            .into_iter()
            .find(|name| match name.to_ascii_lowercase().as_str() {
                "math" => {
                    has("calculus")
                        || has("mathematics")
                        || has("maths")
                        || (has("proof") && has("book"))
                        || (has("theorem") && has("proof") && has("lemma"))
                        || (has("derivative") && has("integral") && has("function"))
                }
                "rust" => has("cargo") || has("crate"),
                "linux" => has("bash") || has("ubuntu") || has("debian"),
                _ => false,
            })
    })
}

fn selected(entries: &str, name: Option<&str>) -> String {
    let mut active = true;
    entries
        .lines()
        .filter(|line| {
            if let Some(section) = header(line) {
                active = name.is_some_and(|n| n.eq_ignore_ascii_case(section));
                return false;
            }
            active
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// Resolve the topic once on a worker's copy. Leave sections for page detection
// only when the book itself provides no clue.
pub fn for_book(entries: &str, title: &str, filename: &str) -> Option<String> {
    topic(entries, title)
        .or_else(|| topic(entries, filename))
        .map(|name| selected(entries, Some(name)))
}

#[derive(Debug, Clone, Default)]
pub struct Glossary {
    /// Longest first, so `liveness probe` wins over `probe`.
    terms: Vec<(String, String)>,
}

/// `Iterator` or `Result` inside a sentence is a name from the code, not the ordinary word.
fn is_name(text: &str, at: usize) -> bool {
    let word = text[at..].split(|c: char| !c.is_alphanumeric()).next();
    let mut letters = word.unwrap_or("").chars();
    let capital = letters.next().is_some_and(char::is_uppercase)
        && letters.next().is_some_and(char::is_lowercase);
    let before = text[..at].trim_end_matches(|c: char| c.is_whitespace() || "\"'“‘(".contains(c));
    capital && !before.is_empty() && !before.ends_with(['.', '!', '?', ':', '•', '—'])
}

impl Glossary {
    pub fn for_page(entries: &str, page: &str) -> Self {
        Self::parse(&selected(entries, topic(entries, page)))
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut terms: Vec<_> = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(term, meaning)| (term.trim().to_ascii_lowercase(), meaning.trim().to_owned()))
            .filter(|(term, meaning)| !term.is_empty() && !meaning.is_empty())
            .collect();
        terms.sort_by_key(|(term, _)| std::cmp::Reverse(term.len()));
        Self { terms }
    }

    /// Replaces every whole-word term and returns the lines that were used.
    pub fn replace(&self, text: &str, mark: impl FnMut(String) -> String) -> (String, Vec<String>) {
        self.replace_in(text, false, mark)
    }

    pub(crate) fn replace_in(
        &self,
        text: &str,
        mark_code: bool,
        mut mark: impl FnMut(String) -> String,
    ) -> (String, Vec<String>) {
        let spans = crate::libre::code_words(text);
        let mut code = spans.as_slice();
        let mut used = Vec::new();
        let mut out = String::with_capacity(text.len());
        let mut offset = 0;
        let mut at = 0;
        for part in text.split_inclusive("\n\n") {
            let lower = part.to_ascii_lowercase();
            let senses = crate::senses::Context::new(&lower);
            let mut word_start = true;
            while at < part.len() {
                while code.first().is_some_and(|&(start, _)| start < offset + at) {
                    code = &code[1..];
                }
                let found = word_start
                    .then(|| self.term_at(&lower, &part[..at], &senses))
                    .flatten()
                    .filter(|&(term, meaning, _, end)| {
                        // Keep explicit acronym phrases (TCP port) and spelling
                        // corrections (RUST to Rust), never inferred senses.
                        let leading_acronym = code.first().is_some_and(|&(start, word)| {
                            start == offset + at
                                && (term.contains(' ') || meaning.eq_ignore_ascii_case(word))
                                && word.bytes().all(|b| b.is_ascii_uppercase())
                        });
                        let candidate = &part[at..end];
                        code.get(usize::from(leading_acronym))
                            .is_none_or(|&(start, _)| offset + end <= start)
                            && !part[end..].starts_with('(')
                            && !candidate
                                .match_indices('(')
                                .any(|(i, _)| candidate[..i].ends_with(joins_word))
                    })
                    .filter(|(term, meaning, ..)| {
                        term.contains(' ')
                            || meaning.is_ascii()
                            || !is_name(part, at)
                            || *term == "table" && crate::senses::table_reference(&lower[at..])
                    });
                if let Some(&(start, value)) = code.first() {
                    if start == offset + at && found.is_none() {
                        at += value.len();
                        if mark_code {
                            out.push_str(&mark(value.to_owned()));
                            for owner in ["’s", "'s"] {
                                if text[offset + at..].starts_with(owner) {
                                    at += owner.len();
                                    break;
                                }
                            }
                        } else {
                            out.push_str(value);
                        }
                        word_start = false;
                        continue;
                    }
                }
                if let Some((term, meaning, plural, end)) = found {
                    let value = if plural {
                        plural_of(meaning)
                    } else {
                        meaning.to_owned()
                    };
                    out.push_str(&mark(value));
                    let line = format!("{term} = {meaning}");
                    if !used.contains(&line) {
                        used.push(line);
                    }
                    at = end;
                    word_start = false;
                    continue;
                }
                let c = part[at..].chars().next().unwrap();
                out.push(c);
                at += c.len_utf8();
                word_start = !joins_word(c);
            }
            offset += part.len();
            at -= part.len();
        }
        (out, used)
    }

    /// The glossary lines a page needs, for the prompt of a language model.
    pub fn lines_for(&self, text: &str) -> Vec<String> {
        self.replace(text, |_| String::new()).1
    }

    fn term_at<'a>(
        &'a self,
        lower: &str,
        before: &str,
        senses: &crate::senses::Context<'_>,
    ) -> Option<(&'a str, &'a str, bool, usize)> {
        let at = before.len();
        let rest = &lower[at..];
        let ends = |rest: &str| {
            let mut next = rest.chars();
            match next.next() {
                Some('.') => !next.next().is_some_and(|c| c.is_ascii_alphanumeric()),
                Some(c) => !joins_word(c),
                None => true,
            }
        };
        let end_of = |term: &str| {
            let tail = rest.strip_prefix(term)?;
            let owner = ["'s", "’s"]
                .into_iter()
                .find(|suffix| tail.strip_prefix(suffix).is_some_and(ends));
            if let Some(owner) = owner {
                return Some((false, at + term.len() + owner.len()));
            }
            if ends(tail) {
                return Some((false, at + term.len()));
            }
            tail.strip_prefix('s')
                .is_some_and(ends)
                .then_some((true, at + term.len() + 1))
        };
        let word = rest.split(|c: char| !c.is_ascii_alphabetic()).next()?;
        let base = crate::senses::singular(word);
        for (term, meaning) in &self.terms {
            if let Some((plural, end)) = end_of(term) {
                return Some((term, meaning, plural, end));
            }
            if base == term && ends(&rest[word.len()..]) {
                return Some((term, meaning, true, at + word.len()));
            }
        }
        if word.is_empty() {
            return None;
        }
        let (_, end) = end_of(word)?;
        let (term, meaning) = senses.lookup(before, word, rest)?;
        Some((term, meaning, word != term, end))
    }
}

fn joins_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '.' | '$' | '@')
}

fn plural_of(meaning: &str) -> String {
    let (word, extra) = meaning
        .split_once(" (")
        .map_or((meaning, String::new()), |(word, extra)| {
            (word, format!(" ({extra}"))
        });
    // «پروب آمادگی» becomes «پروب‌های آمادگی»
    match word.split_once(' ') {
        Some((first, rest)) => format!("{}\u{200c}های {rest}{extra}", first.trim_end_matches('ٔ')),
        None => format!("{word}\u{200c}ها{extra}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glossary_markers_preserve_calls_and_identifiers() {
        for (entries, source, protected) in [
            (DEFAULT, "Use the function call(x, y).", "call(x, y)"),
            ("use my_id = custom", "Use my_id here.", "my_id"),
            ("call(x) = custom", "Use call(x).", "call(x)"),
            (DEFAULT, "Check the LOG for errors.", "LOG"),
        ] {
            let (marked, kept) = crate::libre::protect(source, &Glossary::parse(entries));
            assert_eq!(kept, [protected]);
            assert_eq!(crate::libre::restore(&marked, &kept).unwrap(), source);
        }
    }

    #[test]
    fn glossary_prompts_skip_code_and_unclosed_calls() {
        let glossary = Glossary::parse(DEFAULT);
        for source in [
            "Use the function call(x, y).",
            "Use the function call(",
            "Use print(memory leak).",
            "The rows use table(",
        ] {
            assert!(glossary.lines_for(source).is_empty(), "{source}");
            assert_eq!(glossary.replace(source, |s| s).0, source);
        }
        assert_eq!(glossary.lines_for("Use a function call.").len(), 1);
        let custom = Glossary::parse("function call(x = custom");
        assert!(custom.lines_for("Use the function call(x").is_empty());
    }

    #[test]
    fn adverbs_do_not_turn_verbs_into_nouns() {
        for adverb in [
            "often",
            "always",
            "never",
            "usually",
            "also",
            "sometimes",
            "then",
            "automatically",
            "quietly",
        ] {
            let source = format!("Clients {adverb} log errors.");
            assert!(
                Glossary::default().lines_for(&source).is_empty(),
                "{source}"
            );
        }
    }

    #[test]
    fn furniture_vetoes_outweigh_rows_and_columns() {
        for source in [
            "Rows of seats face the stage. Put the drinks on the table.",
            "Rows of seats surround the table.",
            "Columns flank the table with drinks.",
            "Rows face the table where we eat.",
            "Rows of food cover the table.",
            "Sit at the table between two rows.",
        ] {
            assert!(
                !Glossary::default()
                    .lines_for(source)
                    .iter()
                    .any(|s| s.starts_with("table ")),
                "{source}"
            );
        }
    }

    #[test]
    fn glossary_phrases_can_include_protected_code() {
        let glossary = Glossary::parse("TCP port = درگاه سفارشی");
        let (marked, kept) = crate::libre::protect("Open a TCP port.", &glossary);
        assert_eq!(
            crate::libre::restore(&marked, &kept).unwrap(),
            "Open a درگاه سفارشی."
        );
    }

    #[test]
    fn glossary_context_survives_multiline_code() {
        let text = "call(\n\nrows)\n\nMove the table.\n\nKeep me.";
        let (marked, kept) = crate::libre::protect(text, &Glossary::default());
        assert_eq!(kept, ["call(\n\nrows)"]);
        assert_eq!(crate::libre::restore(&marked, &kept).unwrap(), text);
    }

    #[test]
    fn glossary_abstains_for_subjects_and_modifiers() {
        for (phrase, term) in [
            ("Applications record every database change.", "record"),
            ("Workers record database changes.", "record"),
            ("These pods log errors.", "log"),
            ("Several servers host network services.", "host"),
            ("Clients log server events.", "log"),
            ("The key advantage of a hash map is speed.", "key"),
            ("The key benefit of SQL is portability.", "key"),
        ] {
            assert!(
                !Glossary::default()
                    .lines_for(phrase)
                    .iter()
                    .any(|s| s.starts_with(term)),
                "{phrase}"
            );
        }
    }

    #[test]
    fn technical_senses_are_local_and_checked_like_fixed_terms() {
        let glossary = Glossary::default();
        let source = "Tables store rows.\n\nMove the table.\n\nSee Table 3.";
        let (text, used) = glossary.replace(source, |s| s);
        assert_eq!(text, "جدول‌ها store rows.\n\nMove the table.\n\nSee جدول 3.");
        assert_eq!(used, ["table = جدول"]);
        assert_eq!(
            crate::inspect::problems("The table has rows.", "میز ردیف دارد.", &used).missing_terms,
            1
        );
        for phrase in ["the following table", "table of contents"] {
            assert_eq!(glossary.lines_for(phrase), used);
        }
        assert_eq!(
            glossary.lines_for("columns in the table"),
            ["column = ستون", "table = جدول"]
        );
        for phrase in [
            "following\n\ntable",
            "A table of arrows",
            "A table near rows of chairs",
            "The rows.\n\nA table",
            "Use table.name for rows",
            "A shell on the beach",
            "Use a key idea in SQL",
            "Use the server to log in",
            "Address the problem with the network",
            "In the process of starting Linux",
            "The server will host a party",
            "At this point the stack is empty.",
        ] {
            assert!(
                !Glossary::parse(DEFAULT).lines_for(phrase).iter().any(|s| [
                    "table ", "shell ", "key ", "log ", "address ", "process ", "host ", "point "
                ]
                .iter()
                .any(|k| s.starts_with(k))),
                "{phrase}"
            );
        }
    }

    #[test]
    fn technical_senses_respect_overrides_and_protected_clues() {
        let glossary = Glossary::parse("partition table = custom\ntable = choice");
        assert_eq!(
            glossary.replace("partition table and table rows", |s| s).0,
            "custom and choice rows"
        );
        assert_eq!(
            Glossary::parse(DEFAULT).lines_for("partition table rows"),
            ["partition table = جدول پارتیشن‌ها"]
        );
        let (marked, kept) = crate::libre::protect("Open a TCP port.", &Glossary::default());
        assert_eq!(
            crate::libre::restore(&marked, &kept).unwrap(),
            "Open a TCP پورت."
        );
        for (text, term) in [
            ("primary keys", "key = کلید"),
            ("git branches", "branch = شاخه"),
            ("Linux processes", "process = فرایند"),
            ("container image", "image = ایمیج"),
            ("memory buffers", "buffer = بافر"),
            ("bash shell", "shell = شل"),
        ] {
            assert_eq!(Glossary::default().lines_for(text), [term]);
        }
    }

    #[test]
    fn inferred_terms_keep_the_glossary_word_boundaries() {
        let glossary = Glossary::default();
        assert_eq!(
            glossary.replace("The table’s rows", |s| s).0,
            "The جدول rows"
        );
        assert_eq!(
            glossary.lines_for("Queries use this table."),
            ["table = جدول"]
        );
        assert_eq!(
            Glossary::parse("branch = custom").lines_for("Git branches"),
            ["branch = custom"]
        );
        assert!(glossary.lines_for("The queries use table_id").is_empty());
    }

    #[test]
    fn mathematical_terms_stay_in_topic() {
        for name in ["Calculus Made Easy", "book-of-proof.pdf", "Mathematics"] {
            let entries = for_book(DEFAULT, name, "").unwrap();
            assert!(entries.contains("theorem = قضیه"));
            assert!(!entries.lines().any(|line| line == "table = جدول"));
        }
        assert!(!for_book(DEFAULT, "Rust", "")
            .unwrap()
            .contains("derivative = مشتق"));
        assert!(Glossary::for_page(DEFAULT, "Set a limit")
            .lines_for("set limit")
            .is_empty());
        assert!(
            Glossary::for_page(DEFAULT, "The theorem in Rust sets a limit.")
                .lines_for("set limit")
                .is_empty()
        );
    }

    #[test]
    fn names_from_code_are_not_terms() {
        let glossary = Glossary::parse("iterator = تکرارگر\ntrait = تریت\nrust = Rust");
        assert_eq!(
            glossary.lines_for("It returns impl Iterator<Item = User> in Rust."),
            ["rust = Rust"]
        );
        assert_eq!(
            glossary.lines_for("Iterators are lazy. Traits too.").len(),
            2
        );
    }

    #[test]
    fn whole_terms_are_found_in_every_form() {
        let glossary =
            Glossary::parse("probe = پروب\nliveness probe = زنده (liveness)\nbad line\npod = پاد\nexit code = کد خروج");
        let (text, used) = glossary.replace(
            "Liveness probes check the pod's exit codes. A podman pod.spec probe.",
            |value| format!("<{value}>"),
        );
        assert_eq!(
            text,
            "<زنده\u{200c}ها (liveness)> check the <پاد> <کد\u{200c}های خروج>. A podman pod.spec <پروب>."
        );
        assert_eq!(used.len(), 4);
        assert!(glossary.lines_for("nothing here").is_empty());
    }

    #[test]
    fn linux_and_rust_terms_handle_case_and_plurals() {
        let (text, _) = Glossary::parse(DEFAULT).replace(
            "RUST libraries, drivers, mount options, dangling pointers",
            |word| word,
        );
        assert_eq!(
            text,
            "Rust کتابخانه‌ها, درایور‌ها, گزینه‌های مانت, اشاره‌گر‌های معلق"
        );
    }

    #[test]
    fn sections_use_book_before_page_and_whole_words() {
        let entries = "always = a\n[rust]\nfuture = f\n[linux]\npipe = p";
        let check = |entries: &str, page: &str| {
            Glossary::for_page(entries, page).lines_for("always future pipe")
        };
        for page in ["RUST", "Cargo.toml", "crate"] {
            assert_eq!(check(entries, page), ["always = a", "future = f"]);
        }
        assert_eq!(check(entries, "rusty crates cargoes"), ["always = a"]);
        let book = for_book(entries, "Manual", "linux_guide.pdf").unwrap();
        assert_eq!(check(&book, "Rust"), ["always = a", "pipe = p"]);
        assert_eq!(for_book(entries, "Linux", "rust.pdf").unwrap(), book);
        assert!(for_book(entries, "Manual", "book.pdf").is_none());
    }

    #[test]
    fn built_in_terms_are_complete() {
        assert_eq!(
            Glossary::parse(DEFAULT).terms.len(),
            DEFAULT
                .lines()
                .filter(|line| header(line).is_none())
                .count()
        );
    }
}
