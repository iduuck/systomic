use serde_json::{Map, Value, json};

use crate::registry::all_rules;

/// Generate the JSON Schema (Draft 2020-12) for `systomic.json` / `systomic.jsonc`.
pub fn generate_schema() -> Value {
    let mut rule_properties = Map::new();
    for rule in all_rules() {
        let mut entry = Map::new();
        entry.insert("description".to_string(), Value::String(rule.description.to_string()));
        entry.insert("$ref".to_string(), Value::String("#/$defs/ruleEntry".to_string()));
        rule_properties.insert(rule.name.to_string(), Value::Object(entry));
    }

    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://next.systomic.dev/schema.json",
        "title": "Systomic Configuration",
        "description": "Configuration file for systomic (systomic.json / systomic.jsonc).",
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "$schema": {
                "type": "string",
                "description": "Optional JSON Schema URI for editor autocomplete and validation."
            },
            "extends": {
                "description": "Built-in presets (\"recommended\", \"suggestions\"), relative config files, or npm packages exporting a systomic config (e.g. \"@acme/design-system\" or \"@acme/design-system/systomic.json\").",
                "oneOf": [
                    { "type": "string" },
                    {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                ]
            },
            "reporter": {
                "type": "string",
                "enum": ["pretty", "plain", "json", "github"],
                "default": "pretty",
                "description": "Default CLI output reporter (\"pretty\", \"plain\", \"json\", or \"github\"). Can be overridden via `--reporter`."
            },
            "ignore": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Glob patterns of files and folders to ignore, relative to this config file. `.gitignore` is respected automatically."
            },
            "styling": {
                "type": "object",
                "additionalProperties": false,
                "description": "Shared styling settings used across all class, inline-style, StyleX, and CSS rules.",
                "properties": {
                    "stylesheets": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Global stylesheets (globs relative to this config file) whose classes are available everywhere."
                    },
                    "classAttributes": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "JSX attributes treated as class strings. Include \"...defaults\" to extend the built-in defaults ([\"className\", \"class\"])."
                    },
                    "classHelpers": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Helper functions whose arguments are class strings. Include \"...defaults\" to extend the built-in defaults (cn, clsx, cx, classnames, twMerge, twJoin, cva, tv)."
                    },
                    "styleAttributes": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "JSX attributes treated as style objects. Include \"...defaults\" to extend the built-in defaults ([\"style\", \"xstyle\"])."
                    }
                }
            },
            "resolve": {
                "type": "object",
                "additionalProperties": false,
                "description": "Module and design-system package resolution settings (backed by oxc_resolver).",
                "properties": {
                    "tsconfig": {
                        "type": "string",
                        "description": "Path to tsconfig.json relative to this config file. Auto-detected when omitted."
                    },
                    "alias": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "description": "Fallback import alias prefixes when not covered by tsconfig paths (e.g. { \"@/\": \"src/\" })."
                    },
                    "packages": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Package name globs followed into node_modules for `@systomic-*` annotations (e.g. [\"@acme/*\"])."
                    },
                    "conditions": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Package.json `exports` conditions tried in order."
                    }
                }
            },
            "overlays": {
                "type": "object",
                "additionalProperties": false,
                "description": "Shared overlay component list for overlay rules.",
                "properties": {
                    "include": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Component names that always count as overlays."
                    },
                    "exclude": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Component names that never count as overlays."
                    }
                }
            },
            "rules": {
                "type": "object",
                "description": "Rule severities and rule-specific options.",
                "properties": rule_properties,
                "additionalProperties": { "$ref": "#/$defs/ruleEntry" }
            },
            "overrides": {
                "type": "array",
                "description": "Scoped rule overrides matched by file globs relative to this config file.",
                "items": {
                    "type": "object",
                    "required": ["files"],
                    "additionalProperties": false,
                    "properties": {
                        "files": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Glob patterns relative to this config file."
                        },
                        "rules": {
                            "type": "object",
                            "properties": rule_properties,
                            "additionalProperties": { "$ref": "#/$defs/ruleEntry" }
                        }
                    }
                }
            }
        },
        "$defs": {
            "severity": {
                "type": "string",
                "enum": ["off", "warn", "error"]
            },
            "ruleEntry": {
                "oneOf": [
                    { "$ref": "#/$defs/severity" },
                    {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 2,
                        "prefixItems": [
                            { "$ref": "#/$defs/severity" },
                            { "type": "object" }
                        ]
                    }
                ]
            }
        }
    })
}
