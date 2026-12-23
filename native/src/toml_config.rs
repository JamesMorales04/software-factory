//! Isolated TOML helpers.
//!
//! Two deliberately separate surfaces:
//!
//! - `parse_strict_string_tables` is the fail-closed Cargo source-replacement
//!   subset: only bracketed tables of simple quoted string values. Arrays,
//!   inline tables, multiline strings, non-string values, quoted/dotted key
//!   tricks, duplicate keys/tables and unsupported escapes are rejected.
//! - `lookup_string` and `tool_versions` are read-only pin extractors for
//!   `rust-toolchain.toml`/`mise.toml`. They use `toml` for parsing and
//!   unescaping, tolerate unrelated valid TOML (for example a `components`
//!   array) and return only string values at the requested path. They grant
//!   no authority and never widen the Cargo-config subset.
//!
//! Diagnostics are fail-closed categories, not byte-identical legacy messages;
//! duplicate keys/tables and unterminated strings have dedicated errors, other
//! malformed input maps to `InvalidLine`.
//!
//! Decision mechanism: `DETERMINISTIC`. Parsed values are configuration data,
//! never authority.

#![allow(dead_code)]
use std::collections::BTreeMap;

/// Why a document is outside the strict Cargo-config TOML subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StrictTomlError {
    UnsupportedHeader,
    InvalidLine,
    UnterminatedString,
    KeyOutsideTable,
    EmptyKey,
    DuplicateKeyOrTable,
    NonStringValue,
    UnsupportedEscape,
    ControlCharacter,
}

impl StrictTomlError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::UnsupportedHeader => "Cargo config has an unsupported table header",
            Self::InvalidLine => "Cargo config has an invalid key/value line",
            Self::UnterminatedString => "Cargo config has an unterminated string",
            Self::KeyOutsideTable => "Cargo config has a key outside a table",
            Self::EmptyKey => "Cargo config has an empty key",
            Self::DuplicateKeyOrTable => "Cargo config has a duplicate key",
            Self::NonStringValue => "Cargo config values must be quoted strings",
            Self::UnsupportedEscape => "Cargo config uses an unsupported escape",
            Self::ControlCharacter => "Cargo config string is not a simple quoted value",
        }
    }
}

/// Parse the strict `[table] key = "value"` subset used for Cargo source
/// replacement. Section names are flattened back to their dotted spelling so
/// `[source.crates-io]` remains addressable exactly as before.
pub(crate) fn parse_strict_string_tables(
    input: &str,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, StrictTomlError> {
    reject_forbidden_syntax(input)?;
    reject_dotted_and_quoted_keys(input)?;
    reject_duplicate_keys_and_tables(input)?;
    let value: toml::Value = toml::from_str(input).map_err(|_| StrictTomlError::InvalidLine)?;
    let root = value.as_table().ok_or(StrictTomlError::EmptyKey)?;
    let mut sections = BTreeMap::new();
    flatten_tables("", root, &mut sections)?;
    Ok(sections)
}

/// Reject dotted or quoted keys in key/value position. TOML would otherwise
/// turn `crates-io.replace-with = "x"` under `[source]` into the same tree as
/// a `[source.crates-io]` header, which the original restricted parser never
/// accepted.
fn reject_dotted_and_quoted_keys(input: &str) -> Result<(), StrictTomlError> {
    for raw in input.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let Some(end) = line.find(']') else {
                continue;
            };
            let header = &line[1..end];
            if header.contains('"')
                || header.contains('\'')
                || header.chars().any(char::is_whitespace)
                || header.split('.').any(str::is_empty)
            {
                return Err(StrictTomlError::UnsupportedHeader);
            }
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(StrictTomlError::EmptyKey);
        }
        if key.contains('.')
            || key.contains('"')
            || key.contains('\'')
            || key.chars().any(char::is_whitespace)
        {
            return Err(StrictTomlError::UnsupportedHeader);
        }
    }
    Ok(())
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        match quote {
            Some(active) if character == active => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == '#' => return &line[..index],
            None => {}
        }
    }
    line
}

/// Reject duplicate keys or table headers before the TOML crate can collapse
/// them into a generic parse error. TOML forbids both, and the removed parser
/// reported them as a duplicate failure; keeping the dedicated category makes
/// the fail-closed behavior testable. Other malformed TOML (for example a
/// scalar/table collision) remains fail-closed as `InvalidLine`.
fn reject_duplicate_keys_and_tables(input: &str) -> Result<(), StrictTomlError> {
    let mut tables = std::collections::BTreeSet::new();
    let mut keys: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    let mut current = String::new();
    for raw in input.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let Some(end) = rest.find(']') else {
                continue;
            };
            let header = rest[..end].trim();
            if !tables.insert(header.to_owned()) {
                return Err(StrictTomlError::DuplicateKeyOrTable);
            }
            current = header.to_owned();
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        if !keys
            .entry(current.clone())
            .or_default()
            .insert(key.to_owned())
        {
            return Err(StrictTomlError::DuplicateKeyOrTable);
        }
    }
    Ok(())
}

fn flatten_tables(
    prefix: &str,
    table: &toml::Table,
    sections: &mut BTreeMap<String, BTreeMap<String, String>>,
) -> Result<(), StrictTomlError> {
    let mut scalars = BTreeMap::new();
    let mut has_child = false;
    for (key, value) in table {
        if key.is_empty() {
            return Err(StrictTomlError::EmptyKey);
        }
        if !valid_key(key) {
            // Quoted keys and keys with whitespace were never addressable by
            // the original restricted parser; reject them instead of letting
            // the TOML crate normalize them into a different spelling.
            return Err(StrictTomlError::UnsupportedHeader);
        }
        match value {
            toml::Value::Table(child) => {
                has_child = true;
                let name = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_tables(&name, child, sections)?;
            }
            toml::Value::String(value) => {
                scalars.insert(key.clone(), value.clone());
            }
            _ => return Err(StrictTomlError::NonStringValue),
        }
    }
    if prefix.is_empty() {
        if scalars.is_empty() {
            return Ok(());
        }
        return Err(StrictTomlError::KeyOutsideTable);
    }
    if !scalars.is_empty() || has_child {
        let previous = sections.insert(prefix.to_owned(), scalars);
        if previous.is_some() {
            return Err(StrictTomlError::DuplicateKeyOrTable);
        }
    }
    Ok(())
}

/// Accept only TOML bare-key segments. The TOML crate splits dotted headers
/// into segments, so `source.crates-io` remains two valid bare keys.
fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Reject syntax that the TOML crate would accept but the strict subset never
/// did: arrays of tables, multiline strings, inline tables, arrays and
/// non-string escapes. Comments and ordinary quoted strings are skipped.
fn reject_forbidden_syntax(input: &str) -> Result<(), StrictTomlError> {
    let bytes = input.as_bytes();
    let mut index = 0;
    let mut in_basic = false;
    let mut in_literal = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_basic {
            if byte == b'\\' {
                match bytes.get(index + 1).copied() {
                    Some(b'"') | Some(b'\\') => {
                        index += 2;
                        continue;
                    }
                    _ => return Err(StrictTomlError::UnsupportedEscape),
                }
            }
            if byte == b'"' {
                in_basic = false;
            } else if byte == b'\n' || byte == b'\r' {
                return Err(StrictTomlError::UnterminatedString);
            } else if byte < 0x20 {
                return Err(StrictTomlError::ControlCharacter);
            }
            index += 1;
            continue;
        }
        if in_literal {
            if byte == b'\'' {
                in_literal = false;
            } else if byte == b'\n' || byte == b'\r' {
                return Err(StrictTomlError::UnterminatedString);
            } else if byte < 0x20 {
                return Err(StrictTomlError::ControlCharacter);
            }
            index += 1;
            continue;
        }
        match byte {
            b'#' => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'"' => {
                if bytes[index..].starts_with(b"\"\"\"") {
                    return Err(StrictTomlError::UnsupportedEscape);
                }
                in_basic = true;
                index += 1;
            }
            b'\'' => {
                if bytes[index..].starts_with(b"'''") {
                    return Err(StrictTomlError::UnsupportedEscape);
                }
                in_literal = true;
                index += 1;
            }
            b'[' => {
                let line_start = bytes[..index]
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map_or(0, |offset| offset + 1);
                let at_line_start = bytes[line_start..index].iter().all(u8::is_ascii_whitespace);
                if !at_line_start {
                    return Err(StrictTomlError::NonStringValue);
                }
                if bytes[index..].starts_with(b"[[") {
                    return Err(StrictTomlError::UnsupportedHeader);
                }
                index += 1;
            }
            b'{' => return Err(StrictTomlError::NonStringValue),
            _ => index += 1,
        }
    }
    if in_basic || in_literal {
        return Err(StrictTomlError::UnterminatedString);
    }
    Ok(())
}

/// Read one string at an exact table path from a pin file.
///
/// This is a read-only pin extractor, not the strict Cargo-config parser. It
/// tolerates unrelated valid TOML (for example `rust-toolchain.toml`
/// `components = [...]`) and returns only a string at the requested path;
/// missing, non-string or malformed values yield `None`. Callers decide
/// whether absence is a pinning failure.
pub(crate) fn lookup_string(input: &str, path: &[&str]) -> Option<String> {
    let value: toml::Value = toml::from_str(input).ok()?;
    let mut current = &value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str().map(str::to_owned)
}

/// Read string entries from `[tools]` (or the root table when no `[tools]`
/// section exists). Returns `None` when the document is not TOML or has no
/// string entries, so plain `.tool-versions` input keeps its line parser.
///
/// This is a read-only pin-reader surface, not the strict Cargo-config parser:
/// unrelated valid TOML is tolerated, while a non-string entry inside the
/// selected table falls back to the caller's line parser (`None`).
pub(crate) fn tool_versions(input: &str) -> Option<Vec<(String, String)>> {
    let value: toml::Value = toml::from_str(input).ok()?;
    let root = value.as_table()?;
    let tools = root
        .get("tools")
        .and_then(toml::Value::as_table)
        .unwrap_or(root);
    let mut values = Vec::new();
    for (name, value) in tools {
        let toml::Value::String(value) = value else {
            // A non-string tool entry (for example an inline table with
            // options) is outside the simple pin shape this helper replaces.
            // Fall back to the caller's existing line parser instead of
            // silently dropping the entry.
            return None;
        };
        if !name.is_empty() && !value.is_empty() {
            values.push((name.clone(), value.to_owned()));
        }
    }
    (!values.is_empty()).then_some(values)
}

#[cfg(test)]
mod tests {
    use super::{StrictTomlError, lookup_string, parse_strict_string_tables, tool_versions};

    #[test]
    fn accepts_the_minimal_source_replacement_shape() {
        let sections = parse_strict_string_tables(
            r#"
            [source.crates-io]
            replace-with = 'vendored-sources'

            [source.vendored-sources]
            directory = "vendor"
            "#,
        )
        .expect("valid subset");
        assert_eq!(
            sections
                .get("source.crates-io")
                .and_then(|section| section.get("replace-with"))
                .map(String::as_str),
            Some("vendored-sources")
        );
        assert_eq!(
            sections
                .get("source.vendored-sources")
                .and_then(|section| section.get("directory"))
                .map(String::as_str),
            Some("vendor")
        );
    }

    #[test]
    fn keeps_rejecting_inputs_the_old_parser_rejected() {
        for input in [
            "[[source]]\nreplace-with = \"x\"\n",
            "[source]\nreplace-with = vendored-sources\n",
            "[source]\nreplace-with = [\"x\"]\n",
            "[source]\nreplace-with = { value = \"x\" }\n",
            "[source]\nreplace-with = \"a\\nb\"\n",
            "[source]\nreplace-with = \"a\tb\"\n",
            "[source]\nreplace-with = 'a\tb'\n",
            "[source]\nreplace-with = \"a\"\nreplace-with = \"b\"\n",
            "replace-with = \"outside\"\n",
            "[source]\nreplace-with = \"unterminated\n",
            "[\"source\"]\nreplace-with = \"x\"\n",
            "[source]\n\"replace-with\" = \"x\"\n",
            "[source]\ncrates-io.replace-with = \"x\"\n",
        ] {
            assert!(
                parse_strict_string_tables(input).is_err(),
                "input should stay rejected: {input:?}"
            );
        }
        assert_eq!(
            parse_strict_string_tables("[[source]]").expect_err("array of tables"),
            StrictTomlError::UnsupportedHeader
        );
    }

    #[test]
    fn reports_dedicated_fail_closed_diagnostics() {
        assert_eq!(
            parse_strict_string_tables("[source]\nreplace-with = \"a\"\nreplace-with = \"b\"\n")
                .expect_err("duplicate key"),
            StrictTomlError::DuplicateKeyOrTable
        );
        assert_eq!(
            parse_strict_string_tables("[source]\n[source]\n").expect_err("duplicate table"),
            StrictTomlError::DuplicateKeyOrTable
        );
        assert_eq!(
            parse_strict_string_tables("[source]\nreplace-with = \"unterminated\n")
                .expect_err("unterminated string"),
            StrictTomlError::UnterminatedString
        );
        assert_eq!(
            parse_strict_string_tables("[source]\nreplace-with = \"\"\"multi\"\"\"\n")
                .expect_err("multiline string"),
            StrictTomlError::UnsupportedEscape
        );
        assert_eq!(
            parse_strict_string_tables("[source . crates-io]\nreplace-with = \"x\"\n")
                .expect_err("header whitespace"),
            StrictTomlError::UnsupportedHeader
        );
        assert_eq!(
            parse_strict_string_tables("[source..crates]\nreplace-with = \"x\"\n")
                .expect_err("empty header segment"),
            StrictTomlError::UnsupportedHeader
        );
    }

    #[test]
    fn pin_readers_are_read_only_and_do_not_widen_the_cargo_subset() {
        let toolchain =
            "[toolchain]\nchannel = \"1.90.0\"\ncomponents = [\"rustfmt\", \"clippy\"]\n";
        assert!(
            parse_strict_string_tables(toolchain).is_err(),
            "the strict Cargo parser rejects the components array"
        );
        assert_eq!(
            lookup_string(toolchain, &["toolchain", "channel"]).as_deref(),
            Some("1.90.0"),
            "the pin reader tolerates unrelated valid TOML"
        );
        assert_eq!(
            lookup_string(
                "[toolchain]\nchannel = [\"1.90.0\"]\n",
                &["toolchain", "channel"]
            ),
            None,
            "a non-string target is not a pin"
        );
        assert_eq!(
            lookup_string("channel = 1\n", &["channel"]),
            None,
            "a non-string target is not a pin"
        );
        assert_eq!(
            lookup_string("channel = \"unterminated\n", &["channel"]),
            None,
            "malformed TOML is fail-closed for the pin reader"
        );
        let mise = "[tools]\nnode = \"20.19.0\"\n[settings]\nexperimental = true\n";
        let versions = tool_versions(mise).expect("tools");
        assert!(versions.contains(&("node".into(), "20.19.0".into())));
        assert_eq!(
            tool_versions("[tools]\nnode = [\"20\"]\n"),
            None,
            "a non-string tool entry falls back to the line parser"
        );
    }

    #[test]
    fn reads_pins_without_scanning_unrelated_sections() {
        let toolchain = "[toolchain]\nchannel = \"1.90.0\"\n";
        assert_eq!(
            lookup_string(toolchain, &["toolchain", "channel"]).as_deref(),
            Some("1.90.0")
        );
        assert_eq!(lookup_string(toolchain, &["other", "channel"]), None);
        assert_eq!(
            lookup_string("channel = \"1.90.0\"\n", &["channel"]).as_deref(),
            Some("1.90.0")
        );
    }

    #[test]
    fn reads_tool_sections_and_leaves_plain_files_to_the_fallback() {
        let versions =
            tool_versions("[tools]\nnode = \"22.23.2\"\nrust = \"1.90.0\"\n").expect("toml tools");
        assert!(versions.contains(&("node".into(), "22.23.2".into())));
        assert!(versions.contains(&("rust".into(), "1.90.0".into())));
        assert_eq!(tool_versions("nodejs 20.19.0\n"), None);
        assert_eq!(
            tool_versions("[tools]\nnode = { version = \"20\" }\n"),
            None,
            "non-string entries fall back to the existing line parser"
        );
    }
}
