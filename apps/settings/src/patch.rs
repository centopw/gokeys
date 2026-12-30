//! A save is a change, not a document.
//!
//! The window used to send the whole config it had read when it opened, so a
//! change made anywhere else — the menu bar, the toggle hotkey, `gokeysctl` —
//! was silently put back by the next popup the person touched. A save now
//! carries only the fields they changed ([`crate::config_store`] writes it), and
//! that change is applied to the newest config at save time.

use gokeys_core::Config;
use serde_json::Value;

/// Apply `patch` to `base`: objects merge key by key, every other value
/// replaces the one in `base`.
///
/// A key the config does not have is an error rather than a no-op: the window
/// would otherwise show a value that was never stored, and the next read would
/// undo it under the person's hand.
pub fn merge(base: &Config, patch: &Value) -> Result<Config, String> {
    let mut document = serde_json::to_value(base)
        .map_err(|error| format!("cannot read the config to change it: {error}"))?;
    merge_into(&mut document, patch, "")?;
    serde_json::from_value(document)
        .map_err(|error| format!("the change does not fit the config: {error}"))
}

/// The one merge rule, at every depth. `path` is only for the error message.
fn merge_into(base: &mut Value, patch: &Value, path: &str) -> Result<(), String> {
    let Value::Object(patch) = patch else {
        return Err(if path.is_empty() {
            "a change must be an object of settings".to_string()
        } else {
            format!("`{path}` must be an object of settings")
        });
    };
    let Value::Object(base) = base else {
        return Err(format!("`{path}` is a single setting, not a group"));
    };
    for (key, value) in patch {
        let at = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let Some(slot) = base.get_mut(key) else {
            return Err(format!("`{at}` is not a setting"));
        };
        if value.is_object() {
            merge_into(slot, value, &at)?;
        } else {
            *slot = value.clone();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Encoding, Method};

    fn config() -> Config {
        Config::legacy_defaults(gokeys_daemon::config_file::platform())
    }

    /// The reported bug, at the level it happened: the window's copy still says
    /// compound when the file says Unicode, and the person changes only Kiểu gõ.
    /// The charset must survive.
    #[test]
    fn a_change_carries_only_its_own_field() {
        let mut newest = config();
        newest.encoding = Encoding::Unicode;
        let patch = serde_json::json!({ "method": "vni" });
        let merged = merge(&newest, &patch).expect("the change applies");
        assert_eq!(merged.encoding, Encoding::Unicode);
        assert_eq!(merged.method, Method::Vni);
        // Everything the patch did not name is the newest config's value.
        assert_eq!(merged.language, newest.language);
        assert_eq!(merged.switch_key_status, newest.switch_key_status);
    }

    #[test]
    fn a_nested_block_merges_field_by_field() {
        let base = config();
        let patch = serde_json::json!({ "convert": { "from": "tcvn3" } });
        let merged = merge(&base, &patch).expect("the change applies");
        assert_eq!(merged.convert.from, Encoding::Tcvn3);
        // Its siblings kept their stored values.
        assert_eq!(merged.convert.to, base.convert.to);
        assert_eq!(merged.convert.case, base.convert.case);
        assert_eq!(merged.convert.alert_when_done, base.convert.alert_when_done);
    }

    #[test]
    fn a_key_the_config_does_not_have_is_refused() {
        let error = merge(&config(), &serde_json::json!({ "encodings": "unicode" }))
            .expect_err("a typo is refused");
        assert!(error.contains("`encodings` is not a setting"), "{error}");
        let error = merge(&config(), &serde_json::json!({ "convert": { "nope": 1 } }))
            .expect_err("a typo inside a block is refused");
        assert!(error.contains("`convert.nope` is not a setting"), "{error}");
    }

    #[test]
    fn a_change_that_is_not_an_object_is_refused() {
        for patch in [
            serde_json::json!(null),
            serde_json::json!("unicode"),
            serde_json::json!([1]),
        ] {
            let error = merge(&config(), &patch).expect_err("only an object can be a change");
            assert!(error.contains("object of settings"), "{error}");
        }
    }

    #[test]
    fn a_value_type_the_config_refuses_is_an_error_not_a_write() {
        let error = merge(&config(), &serde_json::json!({ "method": "telexx" }))
            .expect_err("an unknown method does not fit the config");
        assert!(error.contains("does not fit"), "{error}");
    }
}
