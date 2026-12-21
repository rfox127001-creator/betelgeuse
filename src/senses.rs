//! Technical nouns whose ordinary translations also make sense in a book.
use std::collections::HashSet;

// Word, translation, supporting words, vetoes.
#[rustfmt::skip]
const SENSES: &[(&str, &str, &str, &str)] = &[
    ("table", "جدول", "row column cell schema database sql query partition lookup hash routing", "chair desk furniture dinner dining kitchen wooden seat drink eat food sit"),
    ("key", "کلید", "primary foreign database sql dictionary map hash encryption private public ssh", "piano keyboard door"),
    ("field", "فیلد", "struct record schema database header packet", "magnetic electric grass"),
    ("record", "رکورد", "database sql schema field tuple", "audio video music"),
    ("column", "ستون", "row table database sql spreadsheet", "newspaper"),
    ("port", "پورت", "tcp udp socket listen localhost network server firewall", "ship harbor wine"),
    ("shell", "شل", "bash command terminal unix linux script prompt zsh", "egg beach turtle"),
    ("process", "فرایند", "pid linux unix kernel thread scheduler subprocess", "manufacturing"),
    ("branch", "شاخه", "git merge commit repository checkout", "bank office"),
    ("bus", "گذرگاه", "cpu pci pcie usb chipset motherboard", "stop passenger"),
    ("cell", "سلول", "spreadsheet row column matrix", "prison biology"),
    ("frame", "فریم", "ethernet packet stack tcp", "picture photo"),
    ("buffer", "بافر", "memory socket byte overflow stream cache", "zone"),
    ("stack", "پشته", "push pop heap memory overflow frame recursion", "paper plate"),
    ("heap", "هیپ", "allocation allocate memory stack binary malloc", "trash"),
    ("tree", "درخت", "node binary subtree traversal directory", "forest garden"),
    ("leaf", "برگ", "node tree subtree", "plant garden"),
    ("root", "ریشه", "node tree filesystem directory", "square cube"),
    ("bug", "باگ", "software code program debugger compiler fix", "insect bite"),
    ("log", "لاگ", "file error event server syslog audit", "wood logarithm"),
    ("host", "میزبان", "network server dns ip remote virtual localhost", "party guest"),
    ("address", "آدرس", "ip ipv4 ipv6 mac memory pointer network socket", "postal street"),
    ("class", "کلاس", "instance constructor inheritance subclass method java", "student teacher"),
    ("object", "شیء", "class instance constructor method attribute", "physical"),
    ("state", "حالت", "machine transition mutable variable thread", "united country"),
    ("pipe", "پایپ", "stdin stdout shell unix linux command", "water gas"),
    ("image", "ایمیج", "docker container registry kubernetes pod", "photo pixel png jpeg"),
    ("volume", "والیوم", "mount disk storage docker kubernetes persistent", "sound audio chapter"),
    ("service", "سرویس", "systemd daemon kubernetes pod clusterip microservice", "customer"),
    ("secret", "سکرت", "kubernetes kubectl configmap pod", "agent"),
    ("lock", "قفل", "mutex thread acquire release concurrency", "door"),
    ("handle", "هندل", "file descriptor window", "door"),
    ("fork", "فورک", "git repository unix syscall", "knife spoon"),
    ("signal", "سیگنال", "unix linux kernel sigterm sigkill process", "traffic"),
];

pub(super) fn singular(word: &str) -> &str {
    match word {
        "leaves" => "leaf",
        "queries" => "query",
        "directories" => "directory",
        "dictionaries" => "dictionary",
        "repositories" => "repository",
        "registries" => "registry",
        "process" | "class" | "address" | "bus" => word,
        "processes" | "classes" | "branches" | "addresses" | "buses" | "hashes" => {
            &word[..word.len() - 2]
        }
        _ => word.strip_suffix('s').unwrap_or(word),
    }
}

pub(super) fn table_reference(rest: &str) -> bool {
    let mut words = rest.split_whitespace();
    words.next() == Some("table")
        && words.next().is_some_and(|w| {
            w.starts_with(|c: char| c.is_ascii_digit())
                || w == "of"
                    && words.next().is_some_and(|s| {
                        s.trim_end_matches(['.', ',', ':', ';', '?', '!']) == "contents"
                    })
        })
}

pub(super) struct Context<'a>(HashSet<&'a str>);

impl<'a> Context<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut words = HashSet::new();
        for word in text
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|s| !s.is_empty())
        {
            words.insert(word);
            words.insert(singular(word));
        }
        Self(words)
    }

    pub fn lookup(
        &self,
        before: &str,
        word: &str,
        rest: &str,
    ) -> Option<(&'static str, &'static str)> {
        let base = singular(word);
        let &(term, meaning, clues, vetoes) = SENSES
            .iter()
            .find(|&&(term, ..)| term == word || term == base)?;
        let has = |list: &str| list.split_whitespace().any(|w| self.0.contains(w));
        if has(vetoes) {
            return None;
        }
        let subject = before
            .split_whitespace()
            .rfind(|word| {
                let word = word.to_ascii_lowercase();
                !word.ends_with("ly")
                    && !matches!(
                        word.as_str(),
                        "often" | "always" | "never" | "also" | "sometimes" | "then"
                    )
            })
            .unwrap_or("");
        let lower = subject.to_ascii_lowercase();
        let prev = lower.as_str();
        let next = rest[word.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches(['.', ',', ':', ';', '?', '!']);
        if term == "table" && (prev == "following" || table_reference(rest)) {
            return Some((term, meaning));
        }
        if !has(clues) {
            return None;
        }
        let among = |list: &str, word: &str| list.split_whitespace().any(|w| w == word);
        let possible_subject = word == term
            && !next.is_empty()
            && !among("a an the this that each following", prev)
            && !among(clues, prev)
            && (prev.ends_with('s') || subject.starts_with(char::is_uppercase));
        let verb = among("table record port process branch stack log host address state pipe lock handle fork signal", term)
            && (possible_subject || among("a an the this that these those it your every each", next)
                || among("to can will must should we you they", prev));
        let other = match term {
            "key" => {
                word == term
                    && next.starts_with(char::is_alphabetic)
                    && !among("is was has and or in of for", next)
            }
            "process" => next == "of",
            "log" => among("in into out on off", next),
            "object" => next == "to",
            "state" => next == "that",
            "address" => matches!(singular(next), "problem" | "issue"),
            _ => false,
        };
        (!verb && !other).then_some((term, meaning))
    }
}
