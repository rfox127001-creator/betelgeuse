//! Fixed translations, one `english = فارسی` per line, so a term reads the same in the whole book.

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
";

#[derive(Debug, Clone, Default)]
pub struct Glossary {
    /// Longest first, so `liveness probe` wins over `probe`.
    terms: Vec<(String, String)>,
}

impl Glossary {
    pub fn parse(text: &str) -> Self {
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
            let found = word_start.then(|| self.term_at(&lower, at)).flatten();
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
        Some((first, rest)) => format!("{first}\u{200c}های {rest}{extra}"),
        None => format!("{word}\u{200c}ها{extra}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn built_in_terms_are_complete() {
        assert_eq!(
            Glossary::parse(DEFAULT).terms.len(),
            DEFAULT.lines().count()
        );
    }
}
