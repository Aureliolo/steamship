use crate::webapi::Branch;

pub const DEFAULT: [&str; 2] = ["default", "public"];

pub const DEFAULT_KEY: &str = "public";

#[must_use]
pub fn is_default(branch: &str) -> bool {
    DEFAULT
        .iter()
        .any(|default| branch.eq_ignore_ascii_case(default))
}

#[must_use]
pub fn find<'branches>(branches: &'branches [Branch], name: &str) -> Option<&'branches Branch> {
    if is_default(name) {
        return branches.iter().find(|found| is_default(&found.name));
    }
    branches
        .iter()
        .find(|found| found.name == name)
        .or_else(|| {
            branches
                .iter()
                .find(|found| found.name.eq_ignore_ascii_case(name))
        })
}

#[must_use]
pub fn shown_name(branch: &str) -> &str {
    if is_default(branch) {
        "default"
    } else {
        branch
    }
}

#[must_use]
pub fn key(branch: &str) -> &str {
    if is_default(branch) {
        DEFAULT_KEY
    } else {
        branch
    }
}

#[must_use]
pub fn typed(branch: &str) -> &str {
    let plain = !branch.starts_with('-')
        && !branch.is_empty()
        && branch
            .chars()
            .all(|each| each.is_ascii_alphanumeric() || matches!(each, '.' | '_' | '-'));
    if plain { branch } else { "<branch>" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_no_shell_or_option_parser_acts_on_is_typed_into_a_command() {
        for plain in ["testing", "Beta_2.0-rc"] {
            assert_eq!(typed(plain), plain);
        }
        for other in ["", "-x", "beta; calc", "a&b", "$(x)", "`x`", "a b", "b\"c"] {
            assert_eq!(typed(other), "<branch>", "{other:?}");
        }
    }

    #[test]
    fn the_default_branch_is_known_by_both_its_names() {
        for default in ["default", "public", "Public"] {
            assert!(is_default(default), "{default}");
        }
        assert!(!is_default("testing"));
    }

    #[test]
    fn steam_takes_the_default_branch_as_public_and_any_other_as_named() {
        assert_eq!(key("default"), "public");
        assert_eq!(key("Public"), "public");
        assert_eq!(key("testing"), "testing");
    }
}
