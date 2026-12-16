use raffia::{Parser, Syntax, ast::Stylesheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssSyntax {
    Css,
    Scss,
}

impl CssSyntax {
    pub fn to_raffia(self) -> Syntax {
        match self {
            Self::Css => Syntax::Css,
            Self::Scss => Syntax::Scss,
        }
    }
}

/// An embedded `<style>` block extracted from an `.astro`, `.vue`, or `.svelte` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssBlock<'a> {
    pub source: &'a str,
    /// Byte offset of `source[0]` in the host file.
    pub offset: usize,
    pub syntax: CssSyntax,
}

/// Parse a CSS or SCSS stylesheet with `raffia`.
pub fn parse_css<'a>(
    source: &'a str,
    syntax: CssSyntax,
) -> Result<Stylesheet<'a>, raffia::error::Error> {
    let mut parser = Parser::new(source, syntax.to_raffia());
    parser.parse::<Stylesheet<'a>>()
}

/// Extract `<style>` blocks (including `<style lang="scss">`) from `.astro`, `.vue`, or `.svelte`
/// files along with their exact byte offsets so diagnostics and autofixes map directly back to the
/// host file.
pub fn extract_embedded_styles<'a>(source: &'a str) -> Vec<CssBlock<'a>> {
    let mut blocks = Vec::new();
    let lower = source.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find("<style") {
        let tag_start = cursor + rel_start;
        let after_tag_name = tag_start + "<style".len();
        // Ensure `<style` is followed by whitespace, `>`, or `/` (not `<styled>`).
        let next_byte = lower.as_bytes().get(after_tag_name).copied();
        if !matches!(next_byte, Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r')) {
            cursor = after_tag_name;
            continue;
        }

        let Some(rel_gt) = lower[after_tag_name..].find('>') else {
            break;
        };
        let open_end = after_tag_name + rel_gt + 1;
        let open_tag = &lower[tag_start..open_end];
        if open_tag.trim_end().ends_with("/>") {
            cursor = open_end;
            continue;
        }

        let Some(rel_close) = lower[open_end..].find("</style") else {
            break;
        };
        let content_end = open_end + rel_close;
        let syntax = if open_tag.contains("scss") {
            CssSyntax::Scss
        } else {
            CssSyntax::Css
        };

        blocks.push(CssBlock {
            source: &source[open_end..content_end],
            offset: open_end,
            syntax,
        });

        cursor = content_end + "</style".len();
    }

    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_css_and_scss() {
        assert!(parse_css(".btn:focus { outline: none; }", CssSyntax::Css).is_ok());
        assert!(parse_css(".btn { &:focus { @apply focus:ring-2; } }", CssSyntax::Scss).is_ok());
    }

    #[test]
    fn extracts_astro_style_blocks_with_exact_offsets() {
        let doc = "<div>Hi</div>\n<style lang=\"scss\">\n.a:focus { color: red; }\n</style>";
        let blocks = extract_embedded_styles(doc);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].syntax, CssSyntax::Scss);
        assert_eq!(
            &doc[blocks[0].offset..blocks[0].offset + blocks[0].source.len()],
            "\n.a:focus { color: red; }\n"
        );
    }
}
