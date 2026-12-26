use std::sync::Once;

use gpui_component::highlighter::{GrammarConfig, LanguageRegistry};

const PROTO_HIGHLIGHTS: &str = include_str!("../../queries/proto/highlights.scm");
const GRAPHQL_HIGHLIGHTS: &str = include_str!("../../queries/graphql/highlights.scm");
const GO_HIGHLIGHTS: &str = include_str!("../../queries/go/highlights.scm");
const PYTHON_HIGHLIGHTS: &str = include_str!("../../queries/python/highlights.scm");
const ECMASCRIPT_HIGHLIGHTS: &str = include_str!("../../queries/ecmascript/highlights.scm");
const JSX_HIGHLIGHTS: &str = include_str!("../../queries/ecmascript/highlights-jsx.scm");
const CMAKE_FIRST: &str = include_str!("../../queries/cmake/highlights-first.scm");
const ELIXIR_FIRST: &str = include_str!("../../queries/elixir/highlights-first.scm");
const ZIG_FIRST: &str = include_str!("../../queries/zig/highlights-first.scm");
const VUE_HIGHLIGHTS: &str = include_str!("../../queries/vue/highlights.scm");
const VUE_INJECTIONS: &str = include_str!("../../queries/vue/injections.scm");

pub fn register_highlight_queries() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        let cpp = [
            tree_sitter_cpp::HIGHLIGHT_QUERY,
            tree_sitter_c::HIGHLIGHT_QUERY,
        ]
        .join("\n");
        set_highlights("cpp", &cpp);
        set_highlights("csharp", tree_sitter_c_sharp::HIGHLIGHTS_QUERY);
        set_highlights("swift", tree_sitter_swift::HIGHLIGHTS_QUERY);
        let cmake = lua_patterns_as_regex(tree_sitter_cmake::HIGHLIGHTS_QUERY);
        set_highlights("cmake", &[CMAKE_FIRST, &cmake].join("\n"));
        adapt_highlights("elixir", |query| [ELIXIR_FIRST, query].join("\n"));
        adapt_highlights("zig", |query| {
            [ZIG_FIRST, &lua_patterns_as_regex(query)].join("\n")
        });
        adapt_highlights("css", |query| query.replace("@variable", "@property"));
        adapt_highlights("sql", |query| query.replace("%d", "[0-9]"));
        set_highlights("proto", PROTO_HIGHLIGHTS);
        set_highlights("graphql", GRAPHQL_HIGHLIGHTS);
        set_highlights("go", GO_HIGHLIGHTS);
        set_highlights("python", PYTHON_HIGHLIGHTS);
        set_highlights("typescript", ECMASCRIPT_HIGHLIGHTS);
        let jsx = [JSX_HIGHLIGHTS, ECMASCRIPT_HIGHLIGHTS].join("\n");
        set_highlights("tsx", &jsx);
        read_javascript_as_tsx();
        register_vue();
    });
}

fn register_vue() {
    let config = GrammarConfig::new(
        "vue",
        tree_sitter_vue_next::LANGUAGE.into(),
        vec!["typescript".into(), "css".into()],
        VUE_HIGHLIGHTS,
        VUE_INJECTIONS,
        "",
    );
    LanguageRegistry::singleton().register("vue", &config);
}

fn read_javascript_as_tsx() {
    let registry = LanguageRegistry::singleton();
    let (Some(mut javascript), Some(tsx)) =
        (registry.language("javascript"), registry.language("tsx"))
    else {
        log::warn!("highlighting: javascript or tsx is not compiled in");
        return;
    };
    javascript.language = tsx.language;
    javascript.highlights = tsx.highlights;
    javascript.locals = tsx.locals;
    registry.register("javascript", &javascript);
    registry.register("jsx", &javascript);
}

fn adapt_highlights(language: &str, adapt: impl FnOnce(&str) -> String) {
    if let Some(config) = LanguageRegistry::singleton().language(language) {
        set_highlights(language, &adapt(&config.highlights));
    }
}

fn lua_patterns_as_regex(query: &str) -> String {
    query
        .replace("#lua-match?", "#match?")
        .replace("%u", "A-Z")
        .replace("%d", "0-9")
}

fn set_highlights(language: &str, highlights: &str) {
    let registry = LanguageRegistry::singleton();
    let Some(mut config) = registry.language(language) else {
        log::warn!("highlighting: {language} is not compiled in");
        return;
    };
    config.highlights = highlights.to_string().into();
    config.locals = Default::default();
    registry.register(language, &config);
}
