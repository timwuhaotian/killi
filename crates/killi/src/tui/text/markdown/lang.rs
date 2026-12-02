/// A language whose code blocks get colors. Rust and the JavaScript family (TypeScript
/// included) get the full treatment — types and calls colored too — in code blocks and
/// in an edit's diff; the rest keep the keyword, string and number colors in blocks.
#[derive(Default, Clone, Copy, PartialEq)]
pub enum Lang {
    #[default]
    Plain,
    Rust,
    Js,
    Py,
    Sh,
    Go,
    Json,
    Config,
    Diff,
}

impl Lang {
    /// The language of the file at `path`, by its extension.
    pub fn of_path(path: &str) -> Lang {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        match name.rsplit_once('.') {
            Some((_, extension)) => Lang::of(extension),
            None => Lang::Plain,
        }
    }

    /// Whether the language gets types and calls colored, and its diff lines highlighted.
    pub fn rich(self) -> bool {
        matches!(self, Lang::Rust | Lang::Js)
    }

    pub(super) fn of(info: &str) -> Lang {
        match info.to_lowercase().as_str() {
            "rust" | "rs" => Lang::Rust,
            "js" | "javascript" | "jsx" | "mjs" | "ts" | "typescript" | "tsx" => Lang::Js,
            "py" | "python" => Lang::Py,
            "sh" | "bash" | "zsh" | "shell" | "console" => Lang::Sh,
            "go" | "golang" => Lang::Go,
            "json" | "jsonc" => Lang::Json,
            "toml" | "yaml" | "yml" | "ini" => Lang::Config,
            "diff" | "patch" => Lang::Diff,
            _ => Lang::Plain,
        }
    }

    pub(super) fn keywords(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "fn",
                "let",
                "mut",
                "pub",
                "struct",
                "enum",
                "impl",
                "trait",
                "use",
                "mod",
                "match",
                "if",
                "else",
                "for",
                "while",
                "loop",
                "return",
                "self",
                "Self",
                "async",
                "await",
                "move",
                "const",
                "static",
                "type",
                "where",
                "crate",
                "super",
                "as",
                "in",
                "ref",
                "dyn",
                "unsafe",
                "break",
                "continue",
                "true",
                "false",
                "extern",
                "union",
                "macro_rules",
                "yield",
                "gen",
                "try",
            ],
            Lang::Js => &[
                "function",
                "const",
                "let",
                "var",
                "return",
                "if",
                "else",
                "for",
                "while",
                "class",
                "new",
                "import",
                "export",
                "from",
                "default",
                "async",
                "await",
                "try",
                "catch",
                "throw",
                "switch",
                "case",
                "break",
                "continue",
                "typeof",
                "interface",
                "type",
                "extends",
                "true",
                "false",
                "null",
                "undefined",
                "this",
                "of",
                "in",
                "enum",
                "namespace",
                "declare",
                "readonly",
                "abstract",
                "implements",
                "keyof",
                "infer",
                "satisfies",
                "is",
                "as",
                "private",
                "public",
                "protected",
                "static",
                "delete",
                "instanceof",
                "yield",
                "finally",
                "do",
            ],
            Lang::Py => &[
                "def", "class", "return", "if", "elif", "else", "for", "while", "import", "from",
                "as", "with", "try", "except", "finally", "raise", "lambda", "pass", "break",
                "continue", "yield", "async", "await", "in", "not", "and", "or", "is", "None",
                "True", "False", "self",
            ],
            Lang::Sh => &[
                "if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac",
                "function", "in", "echo", "cd", "export", "return", "local",
            ],
            Lang::Go => &[
                "func",
                "var",
                "const",
                "type",
                "struct",
                "interface",
                "package",
                "import",
                "return",
                "if",
                "else",
                "for",
                "range",
                "switch",
                "case",
                "default",
                "go",
                "defer",
                "chan",
                "map",
                "select",
                "nil",
                "true",
                "false",
                "break",
                "continue",
            ],
            Lang::Json | Lang::Config => &["true", "false", "null"],
            Lang::Plain | Lang::Diff => &[],
        }
    }

    /// The built-in type names that don't start with a capital.
    pub(super) fn types(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16",
                "i32", "i64", "i128", "isize", "f32", "f64",
            ],
            Lang::Js => &[
                "string", "number", "boolean", "bigint", "symbol", "any", "unknown", "never",
                "void", "object",
            ],
            _ => &[],
        }
    }
}
