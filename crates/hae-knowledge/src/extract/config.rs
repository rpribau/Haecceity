//! `hae.json` / `hae.jsonc` → `ConfigKey` nodes (§2.1): one per leaf, keyed by its
//! dotted path, the value kept (100 characters) unless a key on its path looks secret
//! (`hae_protocol::text::secret_name`, T49-007: the redaction's rule, by shape: `key`,
//! `token`, `secret`, `pass`, `pwd`, `auth`, `cred`, `private`, `session`, `cookie`, `bearer`
//! inside the name, case-insensitive, `_`/`-` ignored). Each `ConfigKey configures` the
//! file's package when there is one.

use super::{Context, FileOut, cap};
use crate::types::{NodeKind, Relation};

pub(crate) fn is_config(path: &str) -> bool {
    matches!(path.rsplit('/').next(), Some("hae.json" | "hae.jsonc"))
}

/// T49-007: the one rule shared with the redaction (`hae_protocol::text::secret_name`).
pub(crate) fn secret_key(key: &str) -> bool {
    hae_protocol::text::secret_name(key)
}

pub(crate) fn extract(ctx: &Context, text: &str, out: &mut FileOut) {
    let Ok(Some(value)) =
        jsonc_parser::parse_to_serde_value::<Option<serde_json::Value>>(text, &Default::default())
    else {
        return;
    };
    let package = ctx.package_of(&out.path).map(|m| m.key());
    let mut leaves = Vec::new();
    flatten(&value, String::new(), false, &mut leaves);
    for (dotted, value, secret) in leaves {
        let key = format!("cfg:{}:{dotted}", out.path);
        let text = match value {
            // T49-015: credential shapes in the value too (a token in a `command` array, a
            // secret flag's argument), before the cut can split one.
            Some(v) if !secret => cap(&hae_protocol::text::hide_credentials(&v), 100),
            _ => String::new(),
        };
        let extra = if secret {
            serde_json::json!({ "secret": true })
        } else {
            serde_json::json!({})
        };
        if out.node(
            key.clone(),
            NodeKind::ConfigKey,
            &dotted,
            &text,
            "config",
            None,
            extra,
        ) && let Some(p) = &package
        {
            out.edge(&key, p, Relation::Configures, "config", None);
        }
    }
}

/// `(dotted key, value as compact JSON or the bare string, secret)` for every leaf.
fn flatten(
    v: &serde_json::Value,
    prefix: String,
    secret: bool,
    out: &mut Vec<(String, Option<String>, bool)>,
) {
    match v {
        serde_json::Value::Object(map) if !map.is_empty() => {
            for (k, child) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(child, key, secret || secret_key(k), out);
            }
        }
        _ if prefix.is_empty() => {}
        serde_json::Value::String(s) => out.push((prefix, Some(s.clone()), secret)),
        other => out.push((prefix, Some(other.to_string()), secret)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_looking_keys() {
        for k in [
            "api_key",
            "apiKey",
            "API-KEY",
            "github_token",
            "Authorization",
            "db_password",
            "OPENAI_KEY",
            "PRIVATE_KEY",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "SESSION_COOKIE",
            "DB_PASSWD",
            "x-auth",
        ] {
            assert!(secret_key(k), "{k}");
        }
        for k in ["model", "providers", "enabled"] {
            assert!(!secret_key(k), "{k}");
        }
        // The rule is a substring match (§2.1): `max_tokens` keeps no value either.
        assert!(secret_key("max_tokens"));
    }
}
