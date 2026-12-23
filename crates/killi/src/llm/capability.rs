use anyhow::{Result, bail};
use serde_json::Value;

use crate::config::{Feature, ResolvedModel, Surface};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestCapabilities {
    pub fast: bool,
    pub persistent: bool,
}

pub(super) fn validate(
    model: &ResolvedModel,
    surface: Surface,
    messages: &[Value],
    tools: &[Value],
    requested: RequestCapabilities,
) -> Result<()> {
    model.capabilities.validate(&model.alias, surface)?;
    model
        .capabilities
        .validate_thinking(&model.alias, &model.thinking)?;
    if !tools.is_empty() && !model.capabilities.tool_use {
        bail!("model `{}` does not support tool use", model.alias);
    }
    if !model.capabilities.image_in && has_new_image(messages) {
        bail!(
            "model `{}` does not support image input; remove the new attachment or switch models",
            model.alias
        );
    }
    for (requested, feature) in [
        (requested.fast, Feature::Fast),
        (requested.persistent, Feature::Persistent),
    ] {
        if requested {
            model.capabilities.require(&model.alias, feature)?;
        }
    }
    Ok(())
}

pub(crate) fn has_new_image(messages: &[Value]) -> bool {
    let start = messages
        .iter()
        .rposition(|message| message["role"] == "assistant")
        .map_or(0, |index| index + 1);
    messages[start..].iter().any(|message| {
        message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|part| part["type"] == "image_url")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Capabilities;
    use serde_json::json;

    fn model() -> ResolvedModel {
        ResolvedModel {
            alias: "m".into(),
            capabilities: Capabilities::default(),
            ..ResolvedModel::unconfigured()
        }
    }

    #[test]
    fn a_new_image_is_refused_but_an_historical_image_reaches_the_adapter() {
        let model = model();
        let historical = json!([
            {"role": "user", "content": [{"type": "image_url", "image_url": {"url": "data:old"}}]},
            {"role": "assistant", "content": "seen"},
            {"role": "user", "content": "continue"}
        ]);
        assert!(
            validate(
                &model,
                Surface::Root,
                historical.as_array().unwrap(),
                &[],
                RequestCapabilities::default()
            )
            .is_ok()
        );
        let new = json!([
            {"role": "user", "content": "old"},
            {"role": "assistant", "content": "answered"},
            {"role": "user", "content": [{"type": "image_url", "image_url": {"url": "data:new"}}]}
        ]);
        let error = validate(
            &model,
            Surface::Root,
            new.as_array().unwrap(),
            &[],
            RequestCapabilities::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("new attachment"), "{error}");
    }

    #[test]
    fn feature_requests_are_checked_without_changing_the_wire_request() {
        let mut model = model();
        let requested = RequestCapabilities {
            fast: true,
            persistent: false,
        };
        assert!(validate(&model, Surface::Root, &[], &[], requested).is_err());
        model.capabilities.fast = crate::config::Support::Supported;
        assert!(validate(&model, Surface::Root, &[], &[], requested).is_ok());
        let client = crate::llm::Client::new(model.clone()).unwrap();
        let messages = json!([{"role": "user", "content": "hello"}]);
        let messages = messages.as_array().unwrap();
        let ordinary = client.prepare(messages, &[], "key").unwrap();
        let requested_wire = client
            .prepare_with(messages, &[], "key", requested, false)
            .unwrap();
        assert_eq!(ordinary.body, requested_wire.body);
        model.capabilities.fast = crate::config::Support::Unsupported;
        assert!(validate(&model, Surface::Root, &[], &[], requested).is_err());
    }

    #[test]
    fn prepare_keeps_the_placeholder_for_historical_images() {
        let client = crate::llm::Client::new(model()).unwrap();
        let historical = json!([
            {"role": "user", "content": [{"type": "image_url", "image_url": {"url": "data:old"}}]},
            {"role": "assistant", "content": "seen"},
            {"role": "user", "content": "continue"}
        ]);
        let prepared = client
            .prepare(historical.as_array().unwrap(), &[], "key")
            .unwrap();
        let body: Value = serde_json::from_slice(&prepared.body).unwrap();
        assert_eq!(
            body["messages"][0]["content"][0]["text"],
            crate::llm::IMAGE_OMITTED
        );
    }
}
