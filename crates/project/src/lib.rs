pub mod css;
pub mod discovery;
pub mod line_index;
pub mod resolver;

use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_parser::{Parser, ParserReturn};
use oxc_span::SourceType;

pub use css::{CssBlock, CssSyntax, extract_embedded_styles, parse_css};
pub use discovery::{FileKind, ProjectFile, discover_files};
pub use line_index::{LineCol, LineIndex};
pub use resolver::ModuleResolver;

/// Determine the `oxc_span::SourceType` for a JS/TS/JSX/TSX file path.
pub fn source_type_for_path(path: &Path) -> Option<SourceType> {
    let ext = path.extension()?.to_str()?;
    match ext {
        "js" | "mjs" | "cjs" => Some(SourceType::mjs().with_jsx(true)),
        "jsx" => Some(SourceType::jsx()),
        "ts" | "mts" | "cts" => Some(SourceType::ts()),
        "tsx" => Some(SourceType::tsx()),
        _ => None,
    }
}

/// Parse a JS/TS/JSX/TSX source string into an Oxc AST allocated inside `allocator`.
pub fn parse_js<'a>(
    allocator: &'a Allocator,
    source_text: &'a str,
    source_type: SourceType,
) -> ParserReturn<'a> {
    Parser::new(allocator, source_text, source_type).parse()
}

/// Normalize a path relative to `root_dir`, falling back to the original path if outside root.
pub fn relative_to_root(root_dir: &Path, file: &Path) -> PathBuf {
    file.strip_prefix(root_dir)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| file.to_path_buf())
}
