use super::*;
use crate::config::NewModel;
use anyhow::bail;

pub(super) async fn plan_models(http: &reqwest::Client, token: &str) -> Result<Vec<NewModel>> {
    let response = http
        .get(format!("{RESOURCE}/models"))
        .header("authorization", format!("Bearer {token}"))
        .send()
        .await?;
    let status = response.status();
    let body = response.bytes().await?;
    if !status.is_success() {
        bail!(
            "HTTP {status}: {}",
            crate::llm::truncate(&String::from_utf8_lossy(&body), 300)
        );
    }
    Ok(models_from(&serde_json::from_slice(&body)?))
}

pub(super) fn models_from(catalog: &Value) -> Vec<NewModel> {
    let listed = catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["visibility"] == "list");
    let mut models: Vec<NewModel> = listed
        .filter_map(|model| {
            Some(NewModel {
                id: model["slug"]
                    .as_str()
                    .filter(|slug| !slug.is_empty())?
                    .to_string(),
                context: model["context_window"].as_u64(),
                efforts: model["supported_reasoning_levels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|level| level["effort"].as_str().map(String::from))
                    .collect(),
                default_effort: model["default_reasoning_level"].as_str().map(String::from),
                capabilities: crate::config::CapabilityPatch::from_catalog(model),
                images: model["input_modalities"]
                    .as_array()
                    .is_some_and(|inputs| inputs.iter().any(|input| input == "image")),
                thinking: true,
                tools: true,
                ..NewModel::default()
            })
        })
        .collect();
    if models.is_empty() {
        let ids = catalog["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| model["id"].as_str());
        models = ids
            .map(|id| NewModel {
                id: id.to_string(),
                thinking: true,
                tools: true,
                ..NewModel::default()
            })
            .collect();
    }
    models
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Support;

    #[test]
    fn fast_and_persistent_come_only_from_the_catalog() {
        let models = models_from(&serde_json::json!({"models": [{
            "slug": "gpt-fast-persistent",
            "visibility": "list",
            "input_modalities": ["text"],
            "capabilities": {"fast": true, "persistent": false}
        }]}));
        assert_eq!(models[0].capabilities.fast, Some(Support::Supported));
        assert_eq!(
            models[0].capabilities.persistent,
            Some(Support::Unsupported)
        );

        let models = models_from(&serde_json::json!({"models": [{
            "slug": "gpt-fast-persistent",
            "visibility": "list",
            "input_modalities": ["text"]
        }]}));
        assert_eq!(models[0].capabilities.fast, None);
        assert_eq!(models[0].capabilities.persistent, None);
    }
}
