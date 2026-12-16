use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

use gpui::SharedString;
use gpui_component::highlighter::LanguageRegistry;
use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator as _};

const MAX_INJECTION_DEPTH: u8 = 4;
const MAX_INJECTION_RANGES: usize = 4096;
const MAX_INJECTION_BYTES: usize = 512 * 1024;
const MAX_INJECTION_LANGUAGE_BYTES: usize = 64;
const MAX_NON_COMBINED_INJECTION_PARSES: usize = 512;
const MAX_SCOPE_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScopeSpan {
    pub(crate) range: Range<usize>,
    pub(crate) header_byte: usize,
    pub(crate) callable: bool,
}

pub fn language_name(name: &str) -> SharedString {
    let name = name.to_lowercase();
    match name.as_str() {
        "plain" | "plaintext" => SharedString::new_static("text"),
        "jsonc" => SharedString::new_static("json"),
        "sh" => SharedString::new_static("bash"),
        "c++" => SharedString::new_static("cpp"),
        "cs" => SharedString::new_static("csharp"),
        "scss" => SharedString::new_static("css"),
        "ex" => SharedString::new_static("elixir"),
        "js" => SharedString::new_static("javascript"),
        "kt" | "kts" | "ktm" => SharedString::new_static("kotlin"),
        "makefile" => SharedString::new_static("make"),
        "md" | "mdx" => SharedString::new_static("markdown"),
        "markdown-inline" => SharedString::new_static("markdown_inline"),
        "php3" | "php4" | "php5" | "phtml" => SharedString::new_static("php"),
        "protobuf" => SharedString::new_static("proto"),
        "py" | "pyi" => SharedString::new_static("python"),
        "rb" => SharedString::new_static("ruby"),
        "rs" => SharedString::new_static("rust"),
        "ts" => SharedString::new_static("typescript"),
        "yml" => SharedString::new_static("yaml"),
        _ => name.into(),
    }
}

pub fn detected_language(path: &str) -> SharedString {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    let language = match name.as_str() {
        "makefile" | "gnumakefile" => "make",
        "cmakelists.txt" => "cmake",
        _ => match name.rsplit_once('.').map(|(_, extension)| extension) {
            Some("jsx" | "mjs" | "cjs") => "javascript",
            Some("mts" | "cts") => "typescript",
            Some("cc" | "cxx" | "hpp" | "hxx") => "cpp",
            Some("h") => "c",
            Some("htm") => "html",
            Some("gql") => "graphql",
            Some("exs") => "elixir",
            Some(
                extension @ ("astro" | "sh" | "bash" | "c" | "cmake" | "cs" | "cpp" | "css"
                | "scss" | "diff" | "ejs" | "ex" | "erb" | "go" | "graphql" | "html"
                | "java" | "js" | "json" | "jsonc" | "kt" | "kts" | "lua" | "md"
                | "mdx" | "php" | "php3" | "php4" | "php5" | "phtml" | "proto" | "py"
                | "pyi" | "rb" | "rs" | "scala" | "sql" | "svelte" | "swift" | "toml"
                | "tsx" | "ts" | "vue" | "yaml" | "yml" | "zig"),
            ) => extension,
            _ => "text",
        },
    };
    language_name(language)
}

struct CompiledLanguage {
    canonical_name: SharedString,
    language: tree_sitter::Language,
    highlights_source: SharedString,
    injections_source: SharedString,
    locals_source: SharedString,
    highlights_query: Option<Query>,
    highlights_captures: Vec<Option<SharedString>>,
    injections_query: Option<Query>,
    injection_content_capture: Option<u32>,
    injection_language_capture: Option<u32>,
}

fn query_cache() -> &'static Mutex<HashMap<SharedString, Arc<CompiledLanguage>>> {
    static CACHE: OnceLock<Mutex<HashMap<SharedString, Arc<CompiledLanguage>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn resolve_compiled(name: &str) -> Option<Arc<CompiledLanguage>> {
    let registry = LanguageRegistry::singleton();
    let config = registry.language(name).or_else(|| {
        let normalized = language_name(name);
        (normalized.as_str() != name)
            .then(|| registry.language(&normalized))
            .flatten()
    })?;
    let grammar = config.language?;

    if let Some(cached) = query_cache()
        .lock()
        .unwrap()
        .get(&config.name)
        .filter(|cached| {
            cached.language == grammar
                && cached.highlights_source == config.highlights
                && cached.injections_source == config.injections
                && cached.locals_source == config.locals
        })
        .cloned()
    {
        return Some(cached);
    }

    let highlights_query = if config.highlights.is_empty() {
        None
    } else {
        match Query::new(&grammar, &config.highlights) {
            Ok(query) => Some(query),
            Err(err) => {
                log::warn!(
                    "failed to compile highlights query for {}: {err}",
                    config.name
                );
                None
            }
        }
    };
    let highlights_captures = highlights_query
        .as_ref()
        .map(|query| {
            query
                .capture_names()
                .iter()
                .map(|cap| {
                    (!cap.is_empty() && !cap.starts_with('_')).then(|| SharedString::from(*cap))
                })
                .collect()
        })
        .unwrap_or_default();

    let injections_query = if config.injections.is_empty() {
        None
    } else {
        match Query::new(&grammar, &config.injections) {
            Ok(query) => Some(query),
            Err(err) => {
                log::warn!(
                    "failed to compile injections query for {}: {err}",
                    config.name
                );
                None
            }
        }
    };
    let injection_content_capture = injections_query.as_ref().and_then(|query| {
        query
            .capture_names()
            .iter()
            .position(|cap| *cap == "injection.content")
            .map(|ix| ix as u32)
    });
    let injection_language_capture = injections_query.as_ref().and_then(|query| {
        query
            .capture_names()
            .iter()
            .position(|cap| *cap == "injection.language")
            .map(|ix| ix as u32)
    });

    let compiled = Arc::new(CompiledLanguage {
        canonical_name: config.name.clone(),
        language: grammar,
        highlights_source: config.highlights,
        injections_source: config.injections,
        locals_source: config.locals,
        highlights_query,
        highlights_captures,
        injections_query,
        injection_content_capture,
        injection_language_capture,
    });

    query_cache()
        .lock()
        .unwrap()
        .insert(config.name, compiled.clone());
    Some(compiled)
}

pub fn highlight(language: &str, text: &str) -> Vec<(Range<usize>, SharedString)> {
    let mut out = Vec::new();
    highlight_with(language, text, |range, name| {
        out.push((range, name.clone()));
    });
    out
}

pub fn highlight_with(
    language: &str,
    text: &str,
    mut sink: impl FnMut(Range<usize>, &SharedString),
) {
    if text.is_empty() {
        return;
    }
    let Some(compiled) = resolve_compiled(language) else {
        return;
    };
    let mut parser = Parser::new();
    highlight_tree(&compiled, text, None, 0, &mut parser, &mut sink, None);
}

pub(crate) fn highlight_and_scopes_with_parser(
    parser: &mut Parser,
    language: &str,
    text: &str,
    mut sink: impl FnMut(Range<usize>, &SharedString),
    scopes: &mut Vec<ScopeSpan>,
) -> bool {
    if text.is_empty() {
        return false;
    }
    let Some(compiled) = resolve_compiled(language) else {
        return false;
    };
    highlight_tree(&compiled, text, None, 0, parser, &mut sink, Some(scopes));
    true
}

fn highlight_tree(
    compiled: &Arc<CompiledLanguage>,
    text: &str,
    included_ranges: Option<&[tree_sitter::Range]>,
    depth: u8,
    parser: &mut Parser,
    sink: &mut dyn FnMut(Range<usize>, &SharedString),
    mut scopes: Option<&mut Vec<ScopeSpan>>,
) {
    if parser.set_language(&compiled.language).is_err() {
        return;
    }
    match included_ranges {
        Some(ranges) => {
            if parser.set_included_ranges(ranges).is_err() {
                return;
            }
        }
        None => {
            let _ = parser.set_included_ranges(&[]);
        }
    }
    let Some(tree) = parser.parse(text.as_bytes(), None) else {
        return;
    };

    if let Some(scopes) = scopes.as_deref_mut()
        && compiled.canonical_name.as_ref() != "markdown_inline"
    {
        collect_scopes(tree.root_node(), text.len(), scopes);
    }

    if let Some(query) = &compiled.highlights_query {
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
        let mut last_range: Option<Range<usize>> = None;
        while let Some(query_match) = matches.next() {
            for cap in query_match.captures() {
                let Some(Some(name)) = compiled.highlights_captures.get(cap.index as usize) else {
                    continue;
                };
                let range = cap.node.start_byte()..cap.node.end_byte();
                if range.start >= range.end || range.end > text.len() {
                    continue;
                }
                if last_range.as_ref() == Some(&range) {
                    continue;
                }
                last_range = Some(range.clone());
                sink(range, name);
            }
        }
    }

    if depth >= MAX_INJECTION_DEPTH {
        return;
    }
    let Some(inj_query) = &compiled.injections_query else {
        return;
    };
    let Some(content_cap_ix) = compiled.injection_content_capture else {
        return;
    };

    let batches = collect_injections(compiled, inj_query, content_cap_ix, &tree, text);
    drop(tree);

    for (injected, ranges) in batches {
        highlight_tree(
            &injected,
            text,
            Some(&ranges),
            depth + 1,
            parser,
            sink,
            scopes.as_deref_mut(),
        );
    }
}

fn scope_kind(node: tree_sitter::Node<'_>) -> Option<bool> {
    match node.kind() {
        "function_declaration"
        | "function_definition"
        | "function_item"
        | "method_declaration"
        | "method_definition"
        | "method_elem"
        | "constructor_declaration"
        | "function_signature_item"
        | "generator_function_declaration"
        | "func_declaration"
        | "singleton_method"
        | "method"
        | "proc_declaration"
        | "fn_decl"
        | "init_declaration"
        | "create_function" => Some(true),
        "variable_declarator" | "pair" | "public_field_definition" | "field_definition" => {
            let value = node.child_by_field_name("value").or_else(|| {
                let last = u32::try_from(node.named_child_count().checked_sub(1)?).ok()?;
                node.named_child(last)
            })?;
            matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "function" | "generator_function"
            )
            .then_some(true)
        }
        "section" => node
            .named_child(0)
            .is_some_and(|child| matches!(child.kind(), "atx_heading" | "setext_heading"))
            .then_some(false),
        "impl_item"
        | "trait_item"
        | "struct_item"
        | "enum_item"
        | "mod_item"
        | "class_declaration"
        | "class_definition"
        | "abstract_class_declaration"
        | "interface_declaration"
        | "type_declaration"
        | "type_alias_declaration"
        | "enum_declaration"
        | "record_declaration"
        | "struct_declaration"
        | "object_declaration"
        | "protocol_declaration"
        | "extension_declaration"
        | "trait_declaration"
        | "struct_specifier"
        | "class_specifier"
        | "enum_specifier"
        | "namespace_definition"
        | "namespace_declaration"
        | "class"
        | "module"
        | "table"
        | "table_array_element"
        | "create_table"
        | "create_view"
        | "rule_set"
        | "media_statement"
        | "keyframes_statement" => Some(false),
        _ => None,
    }
}

fn scope_header_byte(node: tree_sitter::Node<'_>) -> usize {
    if let Some(name) = node.child_by_field_name("name") {
        return name.start_byte();
    }
    if let Some(decl) = node.child_by_field_name("declarator") {
        return decl.start_byte();
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if !matches!(
            child.kind(),
            "modifiers"
                | "annotation"
                | "marker_annotation"
                | "decorator"
                | "attribute_list"
                | "attribute_item"
                | "attribute_group"
                | "attributes"
                | "visibility_modifier"
                | "comment"
                | "line_comment"
                | "block_comment"
        ) {
            return child.start_byte();
        }
    }
    node.start_byte()
}

fn collect_scopes(root: tree_sitter::Node<'_>, text_len: usize, out: &mut Vec<ScopeSpan>) {
    let mut cursor = root.walk();
    let mut depth = 0usize;
    loop {
        let node = cursor.node();
        if depth > 0
            && node.is_named()
            && node.start_position().row < node.end_position().row
            && let Some(callable) = scope_kind(node)
        {
            let range = node.start_byte()..node.end_byte();
            if range.start < range.end && range.end <= text_len {
                let header_byte = scope_header_byte(node).clamp(range.start, range.end - 1);
                out.push(ScopeSpan {
                    range,
                    header_byte,
                    callable,
                });
            }
        }
        if depth < MAX_SCOPE_DEPTH && cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        while !cursor.goto_next_sibling() {
            if depth == 0 || !cursor.goto_parent() {
                return;
            }
            depth -= 1;
        }
    }
}

type InjectionBatch = (Arc<CompiledLanguage>, Vec<tree_sitter::Range>);

fn collect_injections(
    compiled: &Arc<CompiledLanguage>,
    inj_query: &Query,
    content_cap_ix: u32,
    tree: &tree_sitter::Tree,
    text: &str,
) -> Vec<InjectionBatch> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(inj_query, tree.root_node(), text.as_bytes());
    let mut non_combined: Vec<InjectionBatch> = Vec::new();
    let mut combined_map: HashMap<
        SharedString,
        (Arc<CompiledLanguage>, Vec<tree_sitter::Range>, usize),
    > = HashMap::new();
    let mut resolved_cache: HashMap<SharedString, Option<Arc<CompiledLanguage>>> = HashMap::new();

    while let Some(query_match) = matches.next() {
        let mut lang_name: Option<&str> = None;
        let mut combined = false;
        let mut self_lang = false;
        for prop in inj_query.property_settings(query_match.pattern_index) {
            match prop.key.as_ref() {
                "injection.language" => lang_name = prop.value.as_deref(),
                "injection.combined" => combined = true,
                "injection.self" => self_lang = true,
                _ => {}
            }
        }

        if !combined && non_combined.len() >= MAX_NON_COMBINED_INJECTION_PARSES {
            continue;
        }

        let injected = if self_lang {
            Some(compiled.clone())
        } else {
            let raw_name = lang_name.or_else(|| {
                let lang_cap_ix = compiled.injection_language_capture?;
                let cap = query_match
                    .captures()
                    .iter()
                    .find(|cap| cap.index == lang_cap_ix)?;
                let slice = text.get(cap.node.byte_range())?.trim();
                (!slice.is_empty() && slice.len() <= MAX_INJECTION_LANGUAGE_BYTES).then_some(slice)
            });
            let Some(raw_name) = raw_name else {
                continue;
            };
            if let Some(cached) = resolved_cache.get(raw_name) {
                cached.clone()
            } else {
                let resolved = resolve_compiled(raw_name);
                resolved_cache.insert(SharedString::from(raw_name), resolved.clone());
                resolved
            }
        };
        let Some(injected) = injected else {
            continue;
        };

        let mut ranges: Vec<tree_sitter::Range> = query_match
            .captures()
            .iter()
            .filter(|cap| cap.index == content_cap_ix)
            .map(|cap| cap.node.range())
            .filter(|range| {
                range.start_byte < range.end_byte
                    && range.end_byte <= text.len()
                    && should_include_injection_range(&injected.canonical_name, range, text)
            })
            .collect();
        if ranges.is_empty() {
            continue;
        }

        if combined {
            let entry = combined_map
                .entry(injected.canonical_name.clone())
                .or_insert_with(|| (injected, Vec::new(), 0));
            for range in ranges {
                if entry.1.len() >= MAX_INJECTION_RANGES {
                    break;
                }
                let len = range.end_byte.saturating_sub(range.start_byte);
                if entry.2.saturating_add(len) > MAX_INJECTION_BYTES {
                    break;
                }
                entry.2 += len;
                entry.1.push(range);
            }
        } else {
            ranges = normalize_included_ranges(ranges);
            let total_bytes: usize = ranges
                .iter()
                .map(|r| r.end_byte.saturating_sub(r.start_byte))
                .sum();
            if ranges.len() <= MAX_INJECTION_RANGES && total_bytes <= MAX_INJECTION_BYTES {
                non_combined.push((injected, ranges));
            }
        }
    }

    let blocked = collect_blocked_ranges(&non_combined);
    let mut batches = Vec::with_capacity(non_combined.len() + combined_map.len());
    batches.extend(non_combined);
    for (lang, (injected, ranges, _)) in combined_map {
        let normalized = if lang.as_ref() == "markdown_inline" {
            normalize_markdown_inline_ranges(normalize_included_ranges(ranges), &blocked)
        } else {
            normalize_included_ranges(ranges)
        };
        if !normalized.is_empty() {
            batches.push((injected, normalized));
        }
    }
    batches.sort_by_key(|(_, ranges)| ranges.first().map_or(usize::MAX, |r| r.start_byte));
    batches
}

fn collect_blocked_ranges(batches: &[InjectionBatch]) -> Vec<Range<usize>> {
    let mut blocked: Vec<Range<usize>> = batches
        .iter()
        .flat_map(|(_, ranges)| ranges.iter().map(|r| r.start_byte..r.end_byte))
        .collect();
    if blocked.len() <= 1 {
        return blocked;
    }
    blocked.sort_unstable_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(blocked.len());
    for range in blocked {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn overlaps_blocked(blocked: &[Range<usize>], start: usize, end: usize) -> bool {
    let ix = blocked.partition_point(|r| r.end <= start);
    blocked.get(ix).is_some_and(|r| r.start < end)
}

fn normalize_included_ranges(mut ranges: Vec<tree_sitter::Range>) -> Vec<tree_sitter::Range> {
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_unstable_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then_with(|| b.end_byte.cmp(&a.end_byte))
    });
    let mut normalized: Vec<tree_sitter::Range> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(prev) = normalized.last()
            && range.start_byte < prev.end_byte
        {
            continue;
        }
        normalized.push(range);
    }
    normalized
}

fn normalize_markdown_inline_ranges(
    ranges: Vec<tree_sitter::Range>,
    blocked: &[Range<usize>],
) -> Vec<tree_sitter::Range> {
    if ranges.len() <= 1 {
        return ranges;
    }
    let mut normalized = Vec::with_capacity(ranges.len().min(MAX_INJECTION_RANGES));
    let mut byte_count = 0usize;
    let mut previous: Option<tree_sitter::Range> = None;
    for range in ranges {
        let mut pending = [None, None];
        let mut count = 0usize;
        if let Some(prev) = previous
            && prev.end_byte < range.start_byte
            && !overlaps_blocked(blocked, prev.end_byte, range.start_byte)
        {
            pending[count] = Some(tree_sitter::Range {
                start_byte: prev.end_byte,
                end_byte: range.start_byte,
                start_point: prev.end_point,
                end_point: range.start_point,
            });
            count += 1;
        }
        pending[count] = Some(range);
        count += 1;

        let pending_bytes: usize = pending[..count]
            .iter()
            .flatten()
            .map(|r| r.end_byte.saturating_sub(r.start_byte))
            .sum();
        if normalized.len().saturating_add(count) > MAX_INJECTION_RANGES
            || byte_count.saturating_add(pending_bytes) > MAX_INJECTION_BYTES
        {
            break;
        }
        byte_count += pending_bytes;
        normalized.extend(pending[..count].iter().flatten().copied());
        previous = Some(range);
    }
    normalized
}

fn should_include_injection_range(
    language_name: &SharedString,
    range: &tree_sitter::Range,
    text: &str,
) -> bool {
    if language_name.as_ref() != "markdown_inline" {
        return true;
    }
    let Some(slice) = text.get(range.start_byte..range.end_byte) else {
        return false;
    };
    slice.bytes().any(|byte| {
        matches!(
            byte,
            b'*' | b'_' | b'`' | b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'!' | b'~' | b'$'
        )
    })
}

#[cfg(test)]
mod tests {
    use gpui_component::highlighter::GrammarConfig;

    use super::*;

    fn json_grammar() -> tree_sitter::Language {
        LanguageRegistry::singleton()
            .language("json")
            .unwrap()
            .language
            .unwrap()
    }

    #[test]
    fn language_name_and_extension_detection_map_aliases() {
        assert_eq!(language_name("RS").as_str(), "rust");
        assert_eq!(language_name("C++").as_str(), "cpp");
        assert_eq!(language_name("protobuf").as_str(), "proto");
        assert_eq!(language_name("plain").as_str(), "text");
        assert_eq!(detected_language("src/App.vue").as_str(), "vue");
        assert_eq!(detected_language("src/main.mts").as_str(), "typescript");
        assert_eq!(detected_language("build/CMakeLists.txt").as_str(), "cmake");
        assert_eq!(detected_language("build/Makefile").as_str(), "make");
        assert_eq!(detected_language("dir.rs/README").as_str(), "text");
    }

    #[test]
    fn highlights_json_with_property_precedence_and_skips_internal_captures() {
        let grammar = json_grammar();
        let name = "__test_internal_cap_json__";
        LanguageRegistry::singleton().register(
            name,
            &GrammarConfig::new(
                name,
                grammar,
                vec![],
                r#"
                ((pair key: (string) @_key) (#eq? @_key "\"flag\""))
                (pair key: (string) @property)
                (string) @string
                (true) @boolean
                (number) @number
                "#,
                "",
                "",
            ),
        );

        let source = r#"{"flag": true, "n": 42}"#;
        let spans = highlight(name, source);
        assert!(spans.iter().all(|(_, cap)| !cap.starts_with('_')));

        let flag_start = source.find("\"flag\"").unwrap();
        let flag_end = flag_start + "\"flag\"".len();
        let flag_caps: Vec<_> = spans
            .iter()
            .filter(|(r, _)| *r == (flag_start..flag_end))
            .map(|(_, c)| c.as_str())
            .collect();
        assert_eq!(flag_caps, ["property"]);
        assert!(spans.iter().any(|(_, c)| c.as_str() == "boolean"));
        assert!(spans.iter().any(|(_, c)| c.as_str() == "number"));
    }

    #[test]
    fn executes_static_dynamic_combined_and_bounded_recursive_injections() {
        let grammar = json_grammar();

        let inner_name = "__test_inj_inner__";
        LanguageRegistry::singleton().register(
            inner_name,
            &GrammarConfig::new(
                inner_name,
                grammar.clone(),
                vec![],
                "(number) @number\n(true) @boolean\n",
                "",
                "",
            ),
        );

        let host_name = "__test_inj_host__";
        LanguageRegistry::singleton().register(
            host_name,
            &GrammarConfig::new(
                host_name,
                grammar.clone(),
                vec![inner_name.into()],
                "(pair key: (string) @property)\n(string) @string\n",
                r#"
                ((pair
                   key: (string) @_k
                   value: (string (string_content) @injection.content))
                 (#eq? @_k "\"static\"")
                 (#set! injection.language "__test_inj_inner__"))

                ((pair
                   key: (string (string_content) @injection.language)
                   value: (string (string_content) @injection.content))
                 (#eq? @injection.language "__test_inj_inner__"))

                ((pair
                   key: (string) @_ck
                   value: (string (string_content) @injection.content))
                 (#eq? @_ck "\"combined\"")
                 (#set! injection.language "__test_inj_inner__")
                 (#set! injection.combined))
                "#,
                "",
            ),
        );

        let source = r#"{"static": "[1, true]", "__test_inj_inner__": "42", "combined": "[7]"}"#;
        let spans = highlight(host_name, source);

        let one_pos = source.find('1').unwrap();
        assert!(
            spans
                .iter()
                .any(|(r, c)| *r == (one_pos..one_pos + 1) && c.as_str() == "number")
        );

        let true_pos = source.find("true").unwrap();
        assert!(
            spans
                .iter()
                .any(|(r, c)| *r == (true_pos..true_pos + 4) && c.as_str() == "boolean")
        );

        let dyn_num_pos = source.find("42").unwrap();
        assert!(
            spans
                .iter()
                .any(|(r, c)| *r == (dyn_num_pos..dyn_num_pos + 2) && c.as_str() == "number")
        );

        let comb_pos = source.find('7').unwrap();
        assert!(
            spans
                .iter()
                .any(|(r, c)| *r == (comb_pos..comb_pos + 1) && c.as_str() == "number")
        );

        let self_inj_name = "__test_self_inj__";
        LanguageRegistry::singleton().register(
            self_inj_name,
            &GrammarConfig::new(
                self_inj_name,
                grammar,
                vec![],
                "(number) @number\n",
                "((string (string_content) @injection.content) (#set! injection.self))\n",
                "",
            ),
        );
        let self_source = r#"{"a": "1"}"#;
        let self_spans = highlight(self_inj_name, self_source);
        assert!(!self_spans.is_empty());
    }

    #[test]
    fn cache_invalidates_when_registry_updates_language_queries() {
        let grammar = json_grammar();
        let name = "__test_cache_invalidation__";
        LanguageRegistry::singleton().register(
            name,
            &GrammarConfig::new(name, grammar.clone(), vec![], "(number) @number\n", "", ""),
        );

        let source = r#"{"a": 1}"#;
        let first = highlight(name, source);
        assert!(first.iter().any(|(_, c)| c.as_str() == "number"));
        assert!(!first.iter().any(|(_, c)| c.as_str() == "property"));

        LanguageRegistry::singleton().register(
            name,
            &GrammarConfig::new(
                name,
                grammar,
                vec![],
                "(pair key: (string) @property)\n",
                "",
                "",
            ),
        );

        let second = highlight(name, source);
        assert!(second.iter().any(|(_, c)| c.as_str() == "property"));
        assert!(!second.iter().any(|(_, c)| c.as_str() == "number"));
    }

    #[test]
    fn plain_text_and_unknown_languages_emit_no_spans() {
        assert!(highlight("text", "{\"a\": 1}").is_empty());
        assert!(highlight("unknown_language_xyz", "fn main() {}").is_empty());
        assert!(highlight("json", "").is_empty());
    }

    fn ts_range(start_byte: usize, end_byte: usize) -> tree_sitter::Range {
        tree_sitter::Range {
            start_byte,
            end_byte,
            start_point: tree_sitter::Point::new(0, start_byte),
            end_point: tree_sitter::Point::new(0, end_byte),
        }
    }

    #[test]
    fn markdown_inline_gap_normalization_skips_blocked_non_combined_ranges() {
        let compiled = resolve_compiled("json").unwrap();
        let blocked = collect_blocked_ranges(&[(
            compiled,
            vec![ts_range(25, 38), ts_range(35, 45), ts_range(70, 80)],
        )]);
        assert_eq!(blocked, [25..45, 70..80]);
        let ranges = vec![ts_range(0, 10), ts_range(13, 20), ts_range(50, 60)];
        let normalized = normalize_markdown_inline_ranges(ranges, &blocked);
        let spans: Vec<Range<usize>> = normalized
            .iter()
            .map(|r| r.start_byte..r.end_byte)
            .collect();
        assert_eq!(spans, vec![0..10, 10..13, 13..20, 50..60]);
    }

    #[test]
    fn combined_markdown_inline_respects_fenced_block_boundaries_and_start_byte_order() {
        let grammar = json_grammar();
        let fence_lang = "__test_fence_inner__";
        LanguageRegistry::singleton().register(
            fence_lang,
            &GrammarConfig::new(
                fence_lang,
                grammar.clone(),
                vec![],
                "(number) @number\n",
                "",
                "",
            ),
        );
        let inline_name = "markdown_inline";
        let prev_inline = LanguageRegistry::singleton().language(inline_name);
        LanguageRegistry::singleton().register(
            inline_name,
            &GrammarConfig::new(
                inline_name,
                grammar.clone(),
                vec![],
                "(number) @emphasis\n",
                "",
                "",
            ),
        );
        let host_name = "__test_md_order_host__";
        LanguageRegistry::singleton().register(
            host_name,
            &GrammarConfig::new(
                host_name,
                grammar,
                vec![fence_lang.into(), inline_name.into()],
                "",
                r#"
                ((pair
                   key: (string) @_k
                   value: (string (string_content) @injection.content))
                 (#eq? @_k "\"md\"")
                 (#set! injection.language "markdown_inline")
                 (#set! injection.combined))

                ((pair
                   key: (string) @_fk
                   value: (string (string_content) @injection.content))
                 (#eq? @_fk "\"fence\"")
                 (#set! injection.language "__test_fence_inner__"))
                "#,
                "",
            ),
        );

        let source = r#"{"md": "1 *a*", "fence": "42 *x*", "md": "3 *b*"}"#;
        let spans = highlight(host_name, source);

        let fence_pos = source.find("42").unwrap();
        let fence_end = fence_pos + "42 *x*".len();
        let first_md_pos = source.find("1 ").unwrap();
        assert!(spans.iter().all(|(r, cap)| cap.as_str() != "emphasis"
            || r.end <= fence_pos
            || r.start >= fence_end));
        let first_emph = spans
            .iter()
            .position(|(r, cap)| {
                *r == (first_md_pos..first_md_pos + 1) && cap.as_str() == "emphasis"
            })
            .unwrap();
        let fence_num = spans
            .iter()
            .position(|(r, cap)| *r == (fence_pos..fence_pos + 2) && cap.as_str() == "number")
            .unwrap();
        assert!(first_emph < fence_num);

        let source_fence_first = r#"{"fence": "42 *x*", "md": "7 *b*"}"#;
        let spans_fence_first = highlight(host_name, source_fence_first);
        let f2 = source_fence_first.find("42").unwrap();
        let m2 = source_fence_first.find('7').unwrap();
        let fence_num2 = spans_fence_first
            .iter()
            .position(|(r, cap)| *r == (f2..f2 + 2) && cap.as_str() == "number")
            .unwrap();
        let md_emph2 = spans_fence_first
            .iter()
            .position(|(r, cap)| *r == (m2..m2 + 1) && cap.as_str() == "emphasis")
            .unwrap();
        assert!(fence_num2 < md_emph2);

        let restore = prev_inline.unwrap_or_else(|| GrammarConfig::plain(inline_name));
        LanguageRegistry::singleton().register(inline_name, &restore);
    }
}
