//! Shared input limits and validators for user-supplied text.
//!
//! Violations map to `422 Unprocessable` with a message naming the field.

use crate::error::AppError;

pub const MAX_USER_NAME_CHARS: usize = 60;
/// RFC 5321 path limit.
pub const MAX_EMAIL_CHARS: usize = 254;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_TEXT_CHARS: usize = 10_000;
pub const MAX_RECIPE_STEPS: usize = 100;
pub const MAX_RECIPE_INGREDIENTS: usize = 200;
/// Counts not named in the issue, but each item costs work on insert
/// (sections one statement each), so they are bounded too.
pub const MAX_RECIPE_SECTIONS: usize = 100;
pub const MAX_RECIPE_NOTES: usize = 100;
pub const MAX_RECIPE_TAGS: usize = 100;
/// Limit for tags created by a recipe save; existing longer tags stay usable.
pub const MAX_TAG_CHARS: usize = 40;

/// Rejects `value` if it is longer than `max` characters (not bytes).
pub fn check_max_chars(field: &str, value: &str, max: usize) -> Result<(), AppError> {
    if value.chars().count() > max {
        return Err(AppError::Unprocessable(format!(
            "{field} must be at most {max} characters"
        )));
    }
    Ok(())
}

/// Like [`check_max_chars`] for an optional value.
pub fn check_opt_max_chars(field: &str, value: Option<&str>, max: usize) -> Result<(), AppError> {
    value.map_or(Ok(()), |v| check_max_chars(field, v, max))
}

/// Rejects a value for a NUMERIC(6,2) column with `> 0` check (recipe `sizeNumber`, plan
/// `servings`) unless what will be stored lies between 0.01 and 9999.99. The column rounds
/// half away from zero, so below 0.005 it would become 0 and from 9999.995 on it overflows.
/// Postgres reads a float8 with 15 significant digits, so this compares that reading
/// (9999.994999999996 becomes 9999.995 there). JSON has no NaN/inf; the check is a guard.
pub fn check_two_decimals(field: &str, value: f64) -> Result<(), AppError> {
    let as_postgres_reads_it: f64 = format!("{value:.14e}").parse().unwrap_or(f64::NAN);
    if !(value.is_finite() && (0.005..9999.995).contains(&as_postgres_reads_it)) {
        return Err(AppError::Unprocessable(format!(
            "{field} must be greater than 0 and at most 9999.99 (two decimals)"
        )));
    }
    Ok(())
}

/// Canonical spelling of a user-entered tag: whitespace trimmed and collapsed
/// to single spaces, one leading `#` removed (`" #Meal   Prep "` → `"Meal Prep"`).
/// May return an empty string; case is kept, identity is case-insensitive.
#[must_use]
pub fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_hash = trimmed.strip_prefix('#').unwrap_or(trimmed);
    without_hash
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The spelling a new tag gets (Foodly-FE #714, „Satzanfang groß, Rest klein“), in three steps:
///
/// 1. [`normalize_tag`].
/// 2. Every word lowercase, except a word of 2 to 4 letters written all in capitals (`BBQ`, `XXL`).
///    Words are separated by spaces (`LOW-CARB` is one word); a word with anything but letters is
///    never kept (`5MIN` → `5min`). Not when every word of 2 or more letters of a longer name is
///    in capitals: that is shouting (`LOW CARB` → `Low carb`, while `SÜSS` and `BBQ sauce` stay).
/// 3. The first letter that starts a word part (not right after a letter or digit) uppercase,
///    unless its capital has several characters (`ß`): `5 minuten` → `5 Minuten`, `(vegan)` →
///    `(Vegan)`, `5min` stays.
///
/// Curated tags (with an icon) keep the admin's name and never pass through here. Step 2 follows
/// [`TAG_ACRONYM_RULE`].
#[must_use]
pub fn canonical_tag_name(raw: &str) -> String {
    canonical_tag_name_with(raw, TAG_ACRONYM_RULE)
}

/// Which words step 2 of [`canonical_tag_name`] keeps in capitals. The rule is an open owner
/// decision (#714), hence one switch; [`with_acronyms`] follows it by itself because it only
/// takes over words the canonical form kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum AcronymRule {
    /// No exception: every word lowercase (abbreviations only through curated tags).
    None,
    /// Words of 2 to 4 capitals stay, unless the whole name is shouted (`LOW CARB`).
    Mixed,
    /// Words of 2 to 4 capitals always stay (`LOW CARB` stays).
    Literal,
}

/// The rule in force, see [`AcronymRule`].
pub const TAG_ACRONYM_RULE: AcronymRule = AcronymRule::Mixed;

fn canonical_tag_name_with(raw: &str, rule: AcronymRule) -> String {
    let normalized = normalize_tag(raw);
    let words: Vec<&str> = normalized.split(' ').collect();
    // Words of a single letter do not count: step 3 may capitalize them (`x BBQ` → `X BBQ`), and
    // the result must stay as it is when canonicalized again.
    let lettered: Vec<&&str> = words
        .iter()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .collect();
    let shouted = lettered.len() > 1 && lettered.iter().all(|w| !w.chars().any(char::is_lowercase));
    let lowered = words
        .iter()
        .map(|&word| {
            let keep = match rule {
                AcronymRule::None => false,
                AcronymRule::Mixed => !shouted && is_acronym(word),
                AcronymRule::Literal => is_acronym(word),
            };
            if keep {
                word.to_owned()
            } else {
                word.to_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    // The first letter that starts a word part: not right after a letter or digit (`5min` stays,
    // `5 minuten` → `5 Minuten`, `(vegan)` → `(Vegan)`).
    let mut previous = None::<char>;
    let first = lowered.char_indices().find(|&(_, c)| {
        // A capital of several characters (`ß` → `SS`) would not survive a second pass.
        let starts = c.is_alphabetic()
            && !previous.is_some_and(char::is_alphanumeric)
            && c.to_uppercase().count() == 1;
        previous = Some(c);
        starts
    });
    match first {
        Some((i, c)) => {
            let rest = &lowered[i + c.len_utf8()..];
            format!("{}{}{rest}", &lowered[..i], c.to_uppercase())
        }
        None => lowered,
    }
}

/// A word kept in capitals by [`canonical_tag_name`]: 2 to 4 letters, all uppercase.
fn is_acronym(word: &str) -> bool {
    (2..=4).contains(&word.chars().count())
        && word.chars().all(|c| c.is_alphabetic() && c.is_uppercase())
}

/// `existing` with the abbreviations of `canonical` (Foodly-FE #714: the abbreviation form always
/// wins, whoever saved first): where both have the same words apart from case, a word that is an
/// abbreviation in `canonical` (`BBQ`) replaces the one in `existing` (`Bbq`). Anything else keeps
/// `existing` as it is, so `"bbq"` never lowers an existing `"BBQ"`.
#[must_use]
pub fn with_acronyms(existing: &str, canonical: &str) -> String {
    let old: Vec<&str> = existing.split(' ').collect();
    let new: Vec<&str> = canonical.split(' ').collect();
    if old.len() != new.len()
        || old
            .iter()
            .zip(&new)
            .any(|(o, n)| o.to_lowercase() != n.to_lowercase())
    {
        return existing.to_owned();
    }
    old.iter()
        .zip(&new)
        .map(|(&o, &n)| if is_acronym(n) { n } else { o })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Minimum length of a password in bytes (register and password change).
pub const MIN_PASSWORD_LEN: usize = 8;

/// A new password: at least [`MIN_PASSWORD_LEN`] bytes.
pub fn validate_password(password: &str) -> Result<(), AppError> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err(AppError::Unprocessable(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

/// A user's display name: non-blank and at most [`MAX_USER_NAME_CHARS`].
pub fn validate_user_name(name: &str) -> Result<(), AppError> {
    if name.trim().is_empty() {
        return Err(AppError::Unprocessable("name cannot be empty".into()));
    }
    check_max_chars("name", name.trim(), MAX_USER_NAME_CHARS)
}

/// An email address (already trimmed by the caller or not; it is trimmed
/// here): at most [`MAX_EMAIL_CHARS`] and of the shape `local@domain.tld`.
///
/// Deliberately a plausibility check, not full RFC 5322: no quoted local
/// parts, no IP-literal domains, no whitespace or control characters.
pub fn validate_email(email: &str) -> Result<(), AppError> {
    let email = email.trim();
    if email.is_empty() {
        return Err(AppError::Unprocessable("email cannot be empty".into()));
    }
    check_max_chars("email", email, MAX_EMAIL_CHARS)?;
    if !is_plausible_email(email) {
        return Err(AppError::Unprocessable(
            "email is not a valid address".into(),
        ));
    }
    Ok(())
}

fn is_plausible_email(email: &str) -> bool {
    if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    if local.is_empty() || local.len() > 64 || domain.contains('@') {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels
            .iter()
            .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_tags() {
        assert_eq!(normalize_tag("Meal Prep"), "Meal Prep");
        assert_eq!(normalize_tag(" meal  prep "), "meal prep");
        assert_eq!(normalize_tag("#Meal Prep"), "Meal Prep");
        assert_eq!(normalize_tag(" # Meal\tPrep"), "Meal Prep");
        assert_eq!(normalize_tag("##vegan"), "#vegan");
        assert_eq!(normalize_tag("C#"), "C#");
        assert_eq!(normalize_tag("   "), "");
        assert_eq!(normalize_tag("#"), "");
    }

    #[test]
    fn canonical_tag_names() {
        for (raw, canonical) in [
            ("vegan", "Vegan"),
            ("VEGAN", "Vegan"),
            (" Vegan ", "Vegan"),
            ("low carb", "Low carb"),
            ("Low Carb", "Low carb"),
            ("LOW CARB", "Low carb"),
            ("bbq", "Bbq"),
            ("BBQ sauce", "BBQ sauce"),
            ("grill XXL", "Grill XXL"),
            ("schnell & einfach", "Schnell & einfach"),
            ("ÄPFEL", "Äpfel"),
            ("äpfel", "Äpfel"),
            ("SÜSS", "SÜSS"),
            ("süß", "Süß"),
            ("LOW-CARB", "Low-carb"),
            ("5MIN", "5min"),
            ("XXL BBQ", "Xxl bbq"),
            ("LOW & CARB", "Low & carb"),
            ("BBQ & Grill", "BBQ & grill"),
            ("5 minuten", "5 Minuten"),
            ("(vegan)", "(Vegan)"),
            ("x BBQ", "X BBQ"),
            ("3 x BBQ", "3 X BBQ"),
            ("ßa", "ßa"),
            ("#meal  PREP", "Meal PREP"),
            ("A", "A"),
            ("Ab", "Ab"),
        ] {
            assert_eq!(canonical_tag_name(raw), canonical, "{raw:?}");
            assert_eq!(
                canonical_tag_name(canonical),
                canonical,
                "idempotent for {canonical:?}"
            );
        }
        assert_eq!(canonical_tag_name("   "), "");
        assert_eq!(canonical_tag_name("#"), "");
    }

    #[test]
    fn other_acronym_rules() {
        for (raw, none, literal) in [
            ("LOW CARB", "Low carb", "LOW CARB"),
            ("BBQ sauce", "Bbq sauce", "BBQ sauce"),
            ("SÜSS", "Süss", "SÜSS"),
            ("x BBQ", "X bbq", "X BBQ"),
            ("vegan", "Vegan", "Vegan"),
        ] {
            assert_eq!(
                canonical_tag_name_with(raw, AcronymRule::None),
                none,
                "{raw:?}"
            );
            assert_eq!(
                canonical_tag_name_with(raw, AcronymRule::Literal),
                literal,
                "{raw:?}"
            );
            for (rule, out) in [(AcronymRule::None, none), (AcronymRule::Literal, literal)] {
                assert_eq!(
                    canonical_tag_name_with(out, rule),
                    out,
                    "idempotent {out:?}"
                );
            }
        }
    }

    #[test]
    fn acronyms_win_over_existing_spellings() {
        assert_eq!(with_acronyms("Bbq", "BBQ"), "BBQ");
        assert_eq!(with_acronyms("BBQ", "Bbq"), "BBQ");
        assert_eq!(with_acronyms("Bbq sauce", "BBQ sauce"), "BBQ sauce");
        assert_eq!(with_acronyms("Grill xxl", "Grill XXL"), "Grill XXL");
        assert_eq!(with_acronyms("Süss", "SÜSS"), "SÜSS");
        // Shouting gives no abbreviations, other words are no match.
        assert_eq!(with_acronyms("Low carb", "Low carb"), "Low carb");
        assert_eq!(with_acronyms("Bbq", "BBQ sauce"), "Bbq");
        assert_eq!(with_acronyms("Low  Carb", "LOW Carb"), "Low  Carb");
    }

    #[test]
    fn accepts_ordinary_addresses() {
        for ok in [
            "kolja@example.com",
            "a.b+tag@sub.example.co",
            "  x@y.de  ",
            "ümlaut@bücher.de",
        ] {
            assert!(validate_email(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_malformed_addresses() {
        for bad in [
            "",
            "plain",
            "@example.com",
            "a@",
            "a@localhost",
            "a@b@c.de",
            "a b@c.de",
            "a@.de",
            "a@c..de",
            "a@-c.de",
        ] {
            assert!(validate_email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_overlong_email() {
        let email = format!("a@{}.de", "b".repeat(MAX_EMAIL_CHARS));
        assert!(validate_email(&email).is_err());
    }

    #[test]
    fn name_limit_counts_characters() {
        assert!(validate_user_name(&"ä".repeat(MAX_USER_NAME_CHARS)).is_ok());
        assert!(validate_user_name(&"ä".repeat(MAX_USER_NAME_CHARS + 1)).is_err());
        assert!(validate_user_name("   ").is_err());
    }
}
