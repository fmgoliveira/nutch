//! One-time codes in the text of a notification (D52). A code is never logged
//! or stored.
//!
//! A code is a number (or a short run of capitals and digits) in a text that
//! also says it is one: see [`find`].

use std::hash::{DefaultHasher, Hash, Hasher};

/// The same code again within this long is the same news, told by Windows and
/// by the phone.
const REPEAT_MS: u64 = 10_000;

/// Words that say a text carries a code. Any word ending in "code" does too.
const HINTS: &[&str] = &[
    "codigo",
    "código",
    "codigos",
    "códigos",
    "kode",
    "otp",
    "2fa",
    "signin",
    "verify",
    "verification",
    "verificação",
    "verificacao",
    "verificación",
    "verificacion",
    "vérification",
    "verifizierung",
    "autenticação",
    "autenticacao",
    "autenticación",
    "autenticacion",
    "authentication",
    "authentification",
    "einmalpasswort",
    "einmalkennwort",
    "mtan",
    "clave",
];

const HINT_PHRASES: &[&[&str]] = &[
    &["sign", "in"],
    &["one", "time"],
    &["palavra", "passe", "única"],
    &["palavra", "passe", "unica"],
    &["senha", "única"],
    &["mot", "de", "passe", "à", "usage", "unique"],
    &["contraseña", "de", "un", "solo", "uso"],
];

/// Words ending in "code" that are about something else.
const OTHER_CODES: &[&str] = &[
    "barcode",
    "postcode",
    "zipcode",
    "qrcode",
    "unicode",
    "bytecode",
    "decode",
    "encode",
    "promocode",
    "rabattcode",
    "gutscheincode",
    "aktionscode",
    "vorteilscode",
    "fehlercode",
];

/// A code after one of these is of another sort: "zip code".
const OTHER_BEFORE: &[&str] = &[
    "zip", "postal", "area", "country", "error", "tracking", "referral", "gift", "source", "qr",
    "status", "invite",
];

/// And before one of these: "código postal".
const OTHER_AFTER: &[&[&str]] = &[
    &["postal"],
    &["of", "conduct"],
    &["de", "barras"],
    &["de", "erro"],
    &["de", "error"],
    &["de", "rastreio"],
    &["de", "seguimento"],
    &["de", "seguimiento"],
    &["de", "suivi"],
];

/// A text with any of these sells something; its code is a discount code.
const PROMOTIONS: &[&str] = &[
    "discount",
    "coupon",
    "voucher",
    "promo",
    "promocode",
    "promotional",
    "desconto",
    "cupão",
    "cupao",
    "cupom",
    "promoção",
    "promocional",
    "descuento",
    "cupón",
    "réduction",
    "rabatt",
    "rabattcode",
    "gutschein",
    "gutscheincode",
];

/// A number right after one of these names a thing, not a code.
const NUMBER_OF: &[&str] = &[
    "order",
    "encomenda",
    "pedido",
    "invoice",
    "fatura",
    "factura",
    "ref",
    "reference",
    "referência",
    "referencia",
    "tracking",
    "ticket",
    "ending",
    "terminado",
];

const CURRENCIES: &[&str] = &["eur", "euro", "euros", "usd", "gbp", "brl", "reais", "chf"];

/// A run of letters and digits, by its place in the characters of the text.
struct Word {
    start: usize,
    end: usize,
    lower: String,
}

/// Something that could be the code.
struct Candidate {
    start: usize,
    end: usize,
    /// As it is to be typed.
    code: String,
    six_digits: bool,
}

/// The code in a notification, as it is to be typed.
pub fn find(title: &str, body: &str) -> Option<String> {
    let text: Vec<char> = title.chars().chain(['\n']).chain(body.chars()).collect();
    let words = words(&text);
    if words.iter().any(|w| PROMOTIONS.contains(&w.lower.as_str())) {
        return None;
    }
    let hints = hints(&words);
    if hints.is_empty() {
        return None;
    }
    let mut found = numbers(&text, &words, &hints);
    found.extend(mixed(&text, &words));
    let distance = |c: &Candidate| {
        hints
            .iter()
            .map(|&(start, end)| c.start.saturating_sub(end) + start.saturating_sub(c.end))
            .min()
    };
    found
        .into_iter()
        .min_by_key(|c| (!c.six_digits, distance(c)))
        .map(|c| c.code)
}

/// Who to name under a code: the title, unless it spells the code out, which
/// would put it where codes must not be.
pub fn sender<'a>(code: &str, title: &'a str, app: &'a str) -> &'a str {
    let plain: String = title.chars().filter(char::is_ascii_alphanumeric).collect();
    if title.is_empty() || plain.contains(code) {
        app
    } else {
        title
    }
}

/// Tells a code from its repeat. Only a hash of the last one is held.
#[derive(Default)]
pub struct Recent {
    last: Option<(u64, u64)>,
}

impl Recent {
    /// Whether `code` is news at `now_ms`.
    pub fn take(&mut self, code: &str, now_ms: u64) -> bool {
        let mut hasher = DefaultHasher::new();
        code.hash(&mut hasher);
        let hash = hasher.finish();
        let repeat = self
            .last
            .is_some_and(|(last, at)| last == hash && now_ms.saturating_sub(at) < REPEAT_MS);
        if !repeat {
            self.last = Some((hash, now_ms));
        }
        !repeat
    }
}

fn words(text: &[char]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut start = None;
    for at in 0..=text.len() {
        let inside = text.get(at).is_some_and(|c| c.is_alphanumeric());
        match (inside, start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                let lower = text[from..at].iter().flat_map(|c| c.to_lowercase());
                words.push(Word {
                    start: from,
                    end: at,
                    lower: lower.collect(),
                });
                start = None;
            }
            _ => {}
        }
    }
    words
}

fn begins(words: &[Word], phrase: &[&str]) -> bool {
    words.len() >= phrase.len() && words.iter().zip(phrase).all(|(w, p)| w.lower == *p)
}

/// Where the text says that it carries a code.
fn hints(words: &[Word]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let lower = word.lower.as_str();
        if let Some(phrase) = HINT_PHRASES.iter().find(|p| begins(&words[i..], p)) {
            found.push((word.start, words[i + phrase.len() - 1].end));
            continue;
        }
        let singular = lower.strip_suffix('s').unwrap_or(lower);
        if !HINTS.contains(&lower) && !singular.ends_with("code") {
            continue;
        }
        let other = OTHER_CODES.contains(&singular)
            || i.checked_sub(1)
                .is_some_and(|b| OTHER_BEFORE.contains(&words[b].lower.as_str()))
            || OTHER_AFTER.iter().any(|p| begins(&words[i + 1..], p));
        if !other {
            found.push((word.start, word.end));
        }
    }
    found
}

fn is_digits(word: &Word) -> bool {
    word.lower.bytes().all(|b| b.is_ascii_digit())
}

/// Whether the number from `start` to `end` is part of something else: a price,
/// a percentage, a time, a date, an address, a phone or an order number.
fn is_something_else(text: &[char], words: &[Word], start: usize, end: usize) -> bool {
    let at = |i: Option<usize>| i.and_then(|i| text.get(i).copied());
    let before = |n: usize| at(start.checked_sub(n));
    let after = |n: usize| at(Some(end + n));
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let joins = |c: Option<char>| matches!(c, Some('.' | ',' | ':' | '/'));
    if (joins(before(1)) && digit(before(2))) || (joins(after(0)) && digit(after(1))) {
        return true;
    }
    if matches!(before(1), Some('#' | '+' | '*' | '/' | '\u{2022}')) {
        return true;
    }
    let symbol = |c: Option<char>| matches!(c, Some('€' | '$' | '£' | '%'));
    let spaced = |c: Option<char>| matches!(c, Some(' ' | '\u{a0}'));
    if symbol(before(1))
        || symbol(after(0))
        || (spaced(before(1)) && symbol(before(2)))
        || (spaced(after(0)) && symbol(after(1)))
    {
        return true;
    }
    let previous = words.iter().rev().find(|w| w.end <= start);
    let next = words.iter().find(|w| w.start >= end);
    previous.is_some_and(|w| {
        NUMBER_OF.contains(&w.lower.as_str()) || CURRENCIES.contains(&w.lower.as_str())
    }) || next.is_some_and(|w| CURRENCIES.contains(&w.lower.as_str()))
}

/// Whether "code is 2024" or "code: 2024" leads up to `start`.
fn introduced(text: &[char], hints: &[(usize, usize)], start: usize) -> bool {
    hints.iter().any(|&(_, end)| {
        end <= start && {
            let between: String = text[end..start].iter().collect();
            matches!(
                between.trim().to_lowercase().as_str(),
                ":" | "is" | "is:" | "é" | "é:" | "es" | "est" | "ist"
            )
        }
    })
}

/// Codes of digits: 4 to 8 of them, or two groups of three.
fn numbers(text: &[char], words: &[Word], hints: &[(usize, usize)]) -> Vec<Candidate> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if !is_digits(&words[i]) {
            i += 1;
            continue;
        }
        // Groups a single space or hyphen apart belong together.
        let mut last = i;
        while words.get(last + 1).is_some_and(|next| {
            let end = words[last].end;
            is_digits(next) && next.start == end + 1 && matches!(text[end], ' ' | '\u{a0}' | '-')
        }) {
            last += 1;
        }
        let run = &words[i..=last];
        i = last + 1;
        let lengths: Vec<usize> = run.iter().map(|w| w.lower.len()).collect();
        let whole = lengths == [3, 3];
        // Many short groups are a phone number or a date.
        let dialled =
            run.len() > 1 && lengths.iter().all(|&n| n <= 4) && lengths.iter().sum::<usize>() >= 7;
        if dialled || text[..run[0].start].last() == Some(&'+') {
            continue;
        }
        let spans: Vec<&[Word]> = if whole {
            vec![run]
        } else {
            run.chunks(1).collect()
        };
        for span in spans {
            let (start, end) = (span[0].start, span[span.len() - 1].end);
            let code: String = span.iter().map(|w| w.lower.as_str()).collect();
            if !(4..=8).contains(&code.len()) || is_something_else(text, words, start, end) {
                continue;
            }
            let year = code.len() == 4 && (code.starts_with("19") || code.starts_with("20"));
            if year && !introduced(text, hints, start) {
                continue;
            }
            found.push(Candidate {
                start,
                end,
                six_digits: code.len() == 6,
                code,
            });
        }
    }
    found
}

/// Codes of 6 to 8 capitals and digits, with at least one of each.
fn mixed(text: &[char], words: &[Word]) -> Vec<Candidate> {
    words
        .iter()
        .filter_map(|word| {
            let raw = &text[word.start..word.end];
            let fits = (6..=8).contains(&raw.len())
                && raw
                    .iter()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                && raw.iter().any(char::is_ascii_uppercase)
                && raw.iter().any(char::is_ascii_digit);
            (fits && !is_something_else(text, words, word.start, word.end)).then(|| Candidate {
                start: word.start,
                end: word.end,
                code: raw.iter().collect(),
                six_digits: false,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_codes() {
        let cases = [
            ("Bank", "Your verification code is 482913.", "482913"),
            ("", "482913 is your OTP", "482913"),
            ("Google", "G-582104 is your verification code.", "582104"),
            ("Apple", "Your Apple ID code is: 123 456", "123456"),
            ("Slack", "Your sign-in code: 123-456", "123456"),
            ("GitHub", "Your 2FA code\n9021", "9021"),
            ("Steam", "Steam Guard code: R7KQ4M2", "R7KQ4M2"),
            ("", "Use 55219 as your one-time passcode", "55219"),
            ("", "Your code is 2024", "2024"),
            ("", "Code: 12345678. Expires in 10 minutes.", "12345678"),
            ("482913 is your code", "Do not share it", "482913"),
            ("", "Order 778812 ready. Pickup code 4471", "4471"),
            ("", "Code 7781 for card ending 1234", "7781"),
            ("", "Room 4021: your code is 902133", "902133"),
            ("MB WAY", "O seu código de verificação é 731904.", "731904"),
            ("", "Codigo de confirmacao: 5512", "5512"),
            ("CGD", "Use 004821 para autenticação da compra", "004821"),
            ("", "A sua palavra-passe única: 662 014", "662014"),
            ("", "Introduza o código 3391 para entrar", "3391"),
            ("", "889201 é o seu código. Não o partilhe.", "889201"),
            ("Amazon", "Ihr Bestätigungscode lautet 440912", "440912"),
            ("", "Votre code de vérification : 118273", "118273"),
            ("", "Su código de verificación es 554433", "554433"),
        ];
        for (title, body, code) in cases {
            assert_eq!(find(title, body).as_deref(), Some(code), "{title} | {body}");
        }
    }

    #[test]
    fn leaves_other_numbers_alone() {
        let cases = [
            "Meeting moved to 482913",
            "Your code of conduct review is due in 2026",
            "Verification of your 2025 taxes is complete",
            "Sign in before 14:30 on 25/12/2026",
            "Verify your payment of €1500",
            "Verify your payment of 1500 EUR",
            "Verification total: 199,99",
            "Verify the transfer of $ 2500",
            "Sign in: battery at 100%",
            "Sign in problem? Call +351 912 345 678",
            "Para verificação ligue 912 345 678",
            "Sign in attempt from 192.168.100.200",
            "Sign in to see order #123456",
            "Your tracking code is #99887766",
            "Error code 500123",
            "Use discount code SAVE2024 at checkout",
            "Use o código de desconto VERAO25 hoje",
            "Código postal 4700 Braga",
            "Your zip code 90210 was saved",
            "Open https://example.com/verify/123456",
            "Your verification code was sent",
            "Code review: 12 files, 340 lines",
            "Verification due 2026-12-25",
            "",
        ];
        for body in cases {
            assert_eq!(find("", body), None, "{body}");
        }
    }

    #[test]
    fn the_sender_never_spells_the_code() {
        assert_eq!(sender("482913", "MyBank", "Messages"), "MyBank");
        assert_eq!(sender("482913", "482 913 is your code", "Mail"), "Mail");
        assert_eq!(sender("482913", "", "Messages"), "Messages");
    }

    #[test]
    fn a_repeat_within_seconds_is_not_news() {
        let mut recent = Recent::default();
        assert!(recent.take("482913", 1000));
        assert!(!recent.take("482913", 4000));
        assert!(recent.take("111111", 5000));
        assert!(recent.take("482913", 6000));
        assert!(recent.take("482913", 6000 + REPEAT_MS));
    }
}
