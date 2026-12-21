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

pub const DEFAULT: &str = "\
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
shell = شل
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
";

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
    pub fn replace(
        &self,
        text: &str,
        mut mark: impl FnMut(String) -> String,
    ) -> (String, Vec<String>) {
        let lower = text.to_ascii_lowercase();
        let mut used = Vec::new();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let mut word_start = true;
        while at < text.len() {
            let found = word_start
                .then(|| self.term_at(&lower, at))
                .flatten()
                .filter(|(term, meaning, ..)| {
                    term.contains(' ') || meaning.is_ascii() || !is_name(text, at)
                });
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
            let c = text[at..].chars().next().unwrap();
            out.push(c);
            at += c.len_utf8();
            word_start = !joins_word(c);
        }
        (out, used)
    }

    /// The glossary lines a page needs, for the prompt of a language model.
    pub fn lines_for(&self, text: &str) -> Vec<String> {
        self.replace(text, |_| String::new()).1
    }

    fn term_at<'a>(&'a self, lower: &str, at: usize) -> Option<(&'a str, &'a str, bool, usize)> {
        self.terms.iter().find_map(|(term, meaning)| {
            let rest = lower[at..].strip_prefix(term.as_str())?;
            let ends = |rest: &str| {
                let mut next = rest.chars();
                match next.next() {
                    Some('.') => !next.next().is_some_and(|c| c.is_ascii_alphanumeric()),
                    Some(c) => !joins_word(c),
                    None => true,
                }
            };
            let end = at + term.len();
            for owner in ["'s", "’s"] {
                if rest.strip_prefix(owner).is_some_and(ends) {
                    return Some((term.as_str(), meaning.as_str(), false, end + owner.len()));
                }
            }
            if ends(rest) {
                return Some((term.as_str(), meaning.as_str(), false, end));
            }
            rest.strip_prefix('s').is_some_and(ends).then_some((
                term.as_str(),
                meaning.as_str(),
                true,
                end + 1,
            ))
        })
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
