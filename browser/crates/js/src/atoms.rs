//! Strings and symbols that exist before any script, at fixed positions.
use crate::value::{Str, Symbol};
use std::num::NonZeroU32;

macro_rules! table {
    ($ty:ident, $list:ident; $($name:ident = $text:expr),* $(,)?) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u32)]
        enum Ids { $($name),* }
        $(#[allow(non_upper_case_globals)]
        pub const $name: $ty = $ty(match NonZeroU32::new(Ids::$name as u32 + 1) { Some(n) => n, None => panic!() });)*
        pub const $list: &[&str] = &[$($text),*];
    };
}

pub mod atom {
    use super::*;
    table! { Str, TEXTS;
        empty = "", length = "length", prototype = "prototype", constructor = "constructor", name = "name",
        value = "value", done = "done", next = "next", return_ = "return", throw = "throw", get = "get", set = "set",
        writable = "writable", enumerable = "enumerable", configurable = "configurable", message = "message",
        cause = "cause", errors = "errors", error = "error", suppressed = "suppressed", stack = "stack",
        to_string = "toString", value_of = "valueOf", to_json = "toJSON", then = "then", resolve = "resolve",
        undefined = "undefined", null = "null", true_ = "true", false_ = "false", number = "number",
        boolean = "boolean", string = "string", symbol = "symbol", bigint = "bigint", object = "object",
        function = "function", default = "default", arguments = "arguments", eval = "eval",
        callee = "callee", raw = "raw", index = "index", input = "input", groups = "groups", indices = "indices",
        last_index = "lastIndex", exec = "exec", flags = "flags", global = "global", ignore_case = "ignoreCase",
        multiline = "multiline", dot_all = "dotAll", unicode = "unicode", unicode_sets = "unicodeSets",
        sticky = "sticky", has_indices = "hasIndices", source = "source", async_ = "async", await_ = "await",
        yield_ = "yield", let_ = "let", static_ = "static", of = "of", as_ = "as", from = "from", target = "target",
        meta = "meta", accessor = "accessor", using = "using", defer = "defer", proto = "__proto__",
        use_strict = "use strict", anonymous = "anonymous", nan = "NaN", infinity = "Infinity",
        neg_infinity = "-Infinity", global_this = "globalThis", has = "has", add = "add", delete = "delete",
        keys = "keys", size = "size", apply = "apply", construct = "construct", define_property = "defineProperty",
        delete_property = "deleteProperty", get_own_property_descriptor = "getOwnPropertyDescriptor",
        get_prototype_of = "getPrototypeOf", is_extensible = "isExtensible", own_keys = "ownKeys",
        prevent_extensions = "preventExtensions", set_prototype_of = "setPrototypeOf", join = "join", with = "with",
        proxy = "proxy", revoke = "revoke", promise = "promise", reject = "reject", status = "status",
        reason = "reason", fulfilled = "fulfilled", rejected = "rejected", concat = "concat", raw_json = "rawJSON",
        private_constructor = "#constructor", implements = "implements", interface = "interface",
        package = "package", private = "private", protected = "protected", public = "public", mode = "mode",
        max_byte_length = "maxByteLength", type_ = "type", dispose = "dispose",
        // Bindings that the compiler makes and no script can name.
        p_this = "%this", p_new_target = "%new.target", p_callee = "%callee", p_home = "%home",
        p_default = "*default*", p_fields = "%fields", p_brand = "%brand", p_class = "%class", p_stack = "%dispose",
    }
}

pub mod sym {
    use super::*;
    table! { Symbol, TEXTS;
        iterator = "Symbol.iterator", async_iterator = "Symbol.asyncIterator", has_instance = "Symbol.hasInstance",
        to_primitive = "Symbol.toPrimitive", to_string_tag = "Symbol.toStringTag", species = "Symbol.species",
        is_concat_spreadable = "Symbol.isConcatSpreadable", unscopables = "Symbol.unscopables",
        match_ = "Symbol.match", match_all = "Symbol.matchAll", replace = "Symbol.replace",
        search = "Symbol.search", split = "Symbol.split", dispose = "Symbol.dispose",
        async_dispose = "Symbol.asyncDispose", intl_legacy = "IntlLegacyConstructedSymbol",
    }
}
