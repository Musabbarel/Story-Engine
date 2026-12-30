//! `story-engine explain --markdown`: the error catalog as `docs/ai/errors.md`.

use story_engine::core::error;

pub fn errors_markdown() -> String {
    let mut out = String::from(
        "<!-- GENERATED, do not edit by hand: cargo run -p story-engine-cli -- explain --markdown > docs/ai/errors.md -->\n\
         # Error codes\n\n\
         Source: `engine/src/core/error.rs`. `story-engine explain <code>` prints one entry.\n\n\
         | code | name | cause | fix |\n|---|---|---|---|\n",
    );
    let cell = |s: &str| s.replace('|', "\\|").replace('<', "&lt;").replace('\n', " ");
    let mut all: Vec<_> = error::CATALOG.to_vec();
    all.sort_by_key(|e| e.code);
    for e in all {
        out += &format!("| {} | {} | {} | {} |\n", e.code, e.name, cell(e.cause), cell(e.fix));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_md_is_current() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/ai/errors.md");
        let file = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            file == errors_markdown(),
            "docs/ai/errors.md is out of date: cargo run -p story-engine-cli -- explain --markdown > docs/ai/errors.md"
        );
    }

    #[test]
    fn codes_are_unique() {
        let mut codes: Vec<&str> = error::CATALOG.iter().map(|e| e.code).collect();
        codes.sort_unstable();
        let all = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), all);
    }
}
