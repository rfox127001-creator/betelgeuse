/// Pure-Rust Persian/Arabic contextual shaper and visual RTL BiDi line reorderer for `egui`.
///
/// `egui` lays out text left-to-right without HarfBuzz shaping. This module:
/// 1. Shapes Persian/Arabic letters into Unicode Presentation Forms (respecting ZWNJ and Lam-Alef ligatures).
/// 2. Wraps paragraphs to the panel width in logical order.
/// 3. Reorders each visual line for Right-to-Left reading while preserving embedded English/code
///    identifiers (`docker_container`, `UNIX`, `C23`, numbers) in natural Left-to-Right order.

pub(crate) fn is_persian_arabic(c: char) -> bool {
    matches!(
        c as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

pub(crate) fn is_combining_mark(c: char) -> bool {
    matches!(c as u32, 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED)
}

/// Returns `(isolated, final, initial, medial)` presentation forms for Persian/Arabic letters.
fn letter_forms(c: char) -> Option<(char, char, Option<char>, Option<char>)> {
    let f = match c {
        // Right-joining only (do not connect to following letter)
        'آ' => ('\u{FE81}', '\u{FE82}', None, None),
        'أ' => ('\u{FE83}', '\u{FE84}', None, None),
        'ؤ' => ('\u{FE85}', '\u{FE86}', None, None),
        'إ' => ('\u{FE87}', '\u{FE88}', None, None),
        'ا' => ('\u{FE8D}', '\u{FE8E}', None, None),
        'ة' => ('\u{FE93}', '\u{FE94}', None, None),
        'د' => ('\u{FEA9}', '\u{FEAA}', None, None),
        'ذ' => ('\u{FEAB}', '\u{FEAC}', None, None),
        'ر' => ('\u{FEAD}', '\u{FEAE}', None, None),
        'ز' => ('\u{FEAF}', '\u{FEB0}', None, None),
        'ژ' => ('\u{FB8A}', '\u{FB8B}', None, None),
        'و' => ('\u{FEED}', '\u{FEEE}', None, None),
        // Dual-joining letters
        'ئ' => ('\u{FE89}', '\u{FE8A}', Some('\u{FE8B}'), Some('\u{FE8C}')),
        'ب' => ('\u{FE8F}', '\u{FE90}', Some('\u{FE91}'), Some('\u{FE92}')),
        'پ' => ('\u{FB56}', '\u{FB57}', Some('\u{FB58}'), Some('\u{FB59}')),
        'ت' => ('\u{FE95}', '\u{FE96}', Some('\u{FE97}'), Some('\u{FE98}')),
        'ث' => ('\u{FE99}', '\u{FE9A}', Some('\u{FE9B}'), Some('\u{FE9C}')),
        'ج' => ('\u{FE9D}', '\u{FE9E}', Some('\u{FE9F}'), Some('\u{FEA0}')),
        'چ' => ('\u{FB7A}', '\u{FB7B}', Some('\u{FB7C}'), Some('\u{FB7D}')),
        'ح' => ('\u{FEA1}', '\u{FEA2}', Some('\u{FEA3}'), Some('\u{FEA4}')),
        'خ' => ('\u{FEA5}', '\u{FEA6}', Some('\u{FEA7}'), Some('\u{FEA8}')),
        'س' => ('\u{FEB1}', '\u{FEB2}', Some('\u{FEB3}'), Some('\u{FEB4}')),
        'ش' => ('\u{FEB5}', '\u{FEB6}', Some('\u{FEB7}'), Some('\u{FEB8}')),
        'ص' => ('\u{FEB9}', '\u{FEBA}', Some('\u{FEBB}'), Some('\u{FEBC}')),
        'ض' => ('\u{FEBD}', '\u{FEBE}', Some('\u{FEBF}'), Some('\u{FEC0}')),
        'ط' => ('\u{FEC1}', '\u{FEC2}', Some('\u{FEC3}'), Some('\u{FEC4}')),
        'ظ' => ('\u{FEC5}', '\u{FEC6}', Some('\u{FEC7}'), Some('\u{FEC8}')),
        'ع' => ('\u{FEC9}', '\u{FECA}', Some('\u{FECB}'), Some('\u{FECC}')),
        'غ' => ('\u{FECD}', '\u{FECE}', Some('\u{FECF}'), Some('\u{FED0}')),
        'ف' => ('\u{FED1}', '\u{FED2}', Some('\u{FED3}'), Some('\u{FED4}')),
        'ق' => ('\u{FED5}', '\u{FED6}', Some('\u{FED7}'), Some('\u{FED8}')),
        'ک' | 'ك' => ('\u{FB8E}', '\u{FB8F}', Some('\u{FB90}'), Some('\u{FB91}')),
        'گ' => ('\u{FB92}', '\u{FB93}', Some('\u{FB94}'), Some('\u{FB95}')),
        'ل' => ('\u{FEDD}', '\u{FEDE}', Some('\u{FEDF}'), Some('\u{FEE0}')),
        'م' => ('\u{FEE1}', '\u{FEE2}', Some('\u{FEE3}'), Some('\u{FEE4}')),
        'ن' => ('\u{FEE5}', '\u{FEE6}', Some('\u{FEE7}'), Some('\u{FEE8}')),
        'ه' => ('\u{FEE9}', '\u{FEEA}', Some('\u{FEEB}'), Some('\u{FEEC}')),
        'ی' | 'ي' => ('\u{FBFC}', '\u{FBFD}', Some('\u{FBFE}'), Some('\u{FBFF}')),
        'ـ' => ('ـ', 'ـ', Some('ـ'), Some('ـ')),
        _ => return None,
    };
    Some(f)
}

fn joins_next(c: char) -> bool {
    letter_forms(c)
        .map(|(_, _, init, _)| init.is_some())
        .unwrap_or(false)
}

pub(crate) fn joins_prev(c: char) -> bool {
    letter_forms(c).is_some()
}

pub(crate) fn lam_alef_ligature(alef: char, prev_joins: bool) -> Option<char> {
    match (alef, prev_joins) {
        ('ا', false) => Some('\u{FEFB}'),
        ('ا', true) => Some('\u{FEFC}'),
        ('آ', false) => Some('\u{FEF5}'),
        ('آ', true) => Some('\u{FEF6}'),
        ('أ', false) => Some('\u{FEF7}'),
        ('أ', true) => Some('\u{FEF8}'),
        ('إ', false) => Some('\u{FEF9}'),
        ('إ', true) => Some('\u{FEFA}'),
        _ => None,
    }
}

pub(crate) fn mirror_bracket(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '«' => '»',
        '»' => '«',
        '<' => '>',
        '>' => '<',
        _ => c,
    }
}

pub(crate) fn joins_across(c: char) -> bool {
    joins_next(c) || c == '\u{200d}'
}

pub(crate) fn contextual_letter(c: char, prev_connects: bool, next_connects: bool) -> char {
    let Some((iso, fin, init, med)) = letter_forms(c) else { return c };
    match (prev_connects, next_connects, init, med) {
        (true, true, _, Some(m)) => m,
        (false, true, Some(ini), _) => ini,
        (true, _, _, _) => fin,
        _ => iso,
    }
}

/// Shapes a logical Persian/Arabic string into connected Presentation Forms (still logical order).
pub fn shape_persian_logical(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() * 2);
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        // ZWNJ breaks joining without emitting a visible tofu glyph
        if c == '\u{200C}' || c == '\u{200D}' {
            i += 1;
            continue;
        }
        if is_combining_mark(c) {
            i += 1;
            continue;
        }

        // Look behind for previous non-combining char
        let prev_char = (0..i)
            .rev()
            .map(|k| chars[k])
            .find(|&ch| !is_combining_mark(ch));
        let prev_connects = prev_char.map(joins_next).unwrap_or(false);

        // Handle Lam + Alef ligature
        if c == 'ل' {
            if let Some(next_idx) = ((i + 1)..chars.len()).find(|&k| !is_combining_mark(chars[k])) {
                if let Some(lig) = lam_alef_ligature(chars[next_idx], prev_connects) {
                    out.push(lig);
                    i = next_idx + 1;
                    continue;
                }
            }
        }

        if joins_prev(c) {
            let next_char = ((i + 1)..chars.len())
                .map(|k| chars[k])
                .find(|&ch| !is_combining_mark(ch));
            let next_connects = next_char.map(joins_prev).unwrap_or(false);

            out.push(contextual_letter(c, prev_connects, next_connects));
        } else {
            out.push(c);
        }

        i += 1;
    }
    out
}

// Hack is in the existing monospace fallback list and has the logic and
// set operators missing from the proportional faces.
pub(crate) fn needs_math_font(line: &str) -> bool {
    line.contains(|c: char| "∈∉∅∪∩⊂⊆⇒⇔∀∃∧∨".contains(c))
}

/// Numbers read left to right in Persian too, with their decimal, thousands and percent signs.
fn is_rtl_char(c: char) -> bool {
    is_persian_arabic(c) && !matches!(c, '۰'..='۹' | '٠'..='٩' | '٪' | '٫' | '٬')
}

fn is_ltr_token_char(c: char) -> bool {
    !is_rtl_char(c) && (c.is_alphanumeric() || matches!(c, '∫' | '√' | '∞' | '∂' | '∑' | '∅'))
}

/// Converts one logical line into visual LTR-printable string for `egui`,
/// preserving embedded English/code runs cleanly inside RTL Persian lines.
pub fn reorder_line_for_egui(line: &str) -> String {
    let has_rtl = line.chars().any(is_persian_arabic);
    if !has_rtl {
        return line.to_string();
    }

    let shaped = shape_persian_logical(line);
    let chars: Vec<_> = shaped.chars().map(|ch| (ch, ())).collect();
    reorder_runs(&chars)
        .into_iter()
        .map(|(ch, ())| ch)
        .collect()
}

/// Reorders shaped characters while keeping the original token attached to each glyph.
pub(crate) fn reorder_runs<T: Copy>(chars: &[(char, T)]) -> Vec<(char, T)> {
    // Keep punctuation attached to Latin and mathematical runs, including
    // both ends of a bracketed expression. Tags still identify source words.
    let mut visual = Vec::with_capacity(chars.len());
    let mut end = chars.len();
    while end > 0 {
        let (c, tag) = chars[end - 1];
        if is_rtl_char(c) || c.is_whitespace() || ".,;:!?".contains(c) {
            visual.push((c, tag));
            end -= 1;
            continue;
        }
        let mut start = end - 1;
        while start > 0 && !is_rtl_char(chars[start - 1].0) {
            start -= 1;
        }
        while start < end && chars[start].0.is_whitespace() {
            start += 1;
        }
        let mut first = start;
        let mut last = end;
        // A bracket that belongs to Persian prose is not part of a
        // neighboring Latin run. Paired brackets around code stay intact.
        while first < last && (")]}»".contains(chars[first].0) || chars[first].0.is_whitespace()) {
            first += 1;
        }
        while last > first
            && ("([{«".contains(chars[last - 1].0) || chars[last - 1].0.is_whitespace())
        {
            last -= 1;
        }
        let run = &chars[first..last];
        if run.iter().any(|&(c, _)| is_ltr_token_char(c)) {
            visual.extend(
                chars[last..end]
                    .iter()
                    .rev()
                    .map(|&(c, tag)| (mirror_bracket(c), tag)),
            );
            visual.extend_from_slice(run);
            visual.extend(
                chars[start..first]
                    .iter()
                    .rev()
                    .map(|&(c, tag)| (mirror_bracket(c), tag)),
            );
        } else {
            visual.extend(
                chars[start..end]
                    .iter()
                    .rev()
                    .map(|&(ch, tag)| (mirror_bracket(ch), tag)),
            );
        }
        end = start;
    }
    visual
}

/// Wraps Persian/bilingual text into logical lines fitting `max_chars` and returns
/// visually shaped, BiDi-reordered lines ready to render right-aligned in `egui`.
pub fn format_persian_for_egui(text: &str, max_chars: usize) -> Vec<(bool, String)> {
    let limit = max_chars.clamp(18, 120);
    let cleaned: String = text
        .chars()
        .filter(|&c| !matches!(c, '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}'))
        .collect();

    let mut result = Vec::new();
    for para in cleaned.split('\n') {
        let trimmed = para.trim();
        if trimmed.is_empty() {
            result.push((false, String::new()));
            continue;
        }
        let is_rtl = trimmed.chars().any(is_persian_arabic);
        let mut current = String::new();
        let mut current_len = 0usize;

        for word in trimmed.split_whitespace() {
            let wlen = word.chars().count();
            if current_len > 0 && current_len + 1 + wlen > limit {
                result.push((is_rtl, reorder_line_for_egui(&current)));
                current.clear();
                current_len = 0;
            }
            if !current.is_empty() {
                current.push(' ');
                current_len += 1;
            }
            current.push_str(word);
            current_len += wlen;
        }
        if !current.is_empty() {
            result.push((is_rtl, reorder_line_for_egui(&current)));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_persian_word_with_zwnj_and_lam_alef() {
        let shaped = shape_persian_logical("می‌شود");
        assert!(!shaped.contains('\u{200C}'));
        // م initial, ی final (broken by ZWNJ), ش initial, و final, د isolated
        let chars: Vec<char> = shaped.chars().collect();
        assert_eq!(chars.len(), 5);
        assert_eq!(chars[0], '\u{FEE3}'); // م initial
        assert_eq!(chars[1], '\u{FBFD}'); // ی final
        assert_eq!(chars[2], '\u{FEB7}'); // ش initial

        let lam_alef = shape_persian_logical("سلام");
        assert!(lam_alef.contains('\u{FEFC}')); // final Lam-Alef
    }

    #[test]
    fn mixed_punctuation_stays_with_code() {
        for snippet in ["(/dev/random)", "-l", "[f(x) + 1]", "√(x² + θ)", "xₙ ≤ y"] {
            assert!(reorder_line_for_egui(&format!("برای {snippet} استفاده")).contains(snippet));
        }
        let line = reorder_line_for_egui("برای Linux (نمونه) استفاده");
        assert!(line.contains(&format!("({}) Linux", reorder_line_for_egui("نمونه"))));
    }

    #[test]
    fn persian_numbers_are_not_reversed() {
        for number in [
            "۱۴۰۳",
            "۱۲٫۵",
            "۱٬۰۰۰",
            "۲۵٪",
            "۱۲:۳۰",
            "۳-۵",
            "١٢٫٥٠",
            "Linux ۷.۳",
        ] {
            for line in [format!("مقدار {number} است."), format!("مقدار {number}.")] {
                let shown = reorder_line_for_egui(&line);
                assert!(shown.contains(number), "{line} => {shown}");
            }
        }
        // A list keeps its order for someone reading from the right.
        assert_eq!(reorder_line_for_egui("۱۰، ۲۰"), "۲۰ ،۱۰");
        assert!(reorder_line_for_egui("(۱۲) و").ends_with("(۱۲)"));
    }

    #[test]
    fn preserves_english_term_ltr_inside_rtl_persian_line() {
        let line = reorder_line_for_egui("از ماژول docker_container استفاده کنید");
        assert!(line.contains("docker_container"));
        // The English identifier must NOT be reversed
        assert!(!line.contains("reniatnoc_rekcod"));
    }
}
