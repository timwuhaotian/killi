use super::*;
use crate::config::{Config, Surface};

#[derive(Clone, Default)]
pub(crate) enum Worker {
    #[default]
    Inherit,
    Model {
        client: Rc<Client>,
        efforts: Vec<String>,
    },
    Effort {
        thinking: Thinking,
        compatible: HashSet<String>,
    },
}

impl Worker {
    pub(crate) fn resolve(config: &Config) -> Result<Self> {
        let effort = config.worker_effort.as_deref();
        if effort.is_some_and(|value| value.trim().is_empty()) {
            bail!("worker_effort cannot be blank");
        }
        if let Some(alias) = config.worker_model.as_deref() {
            if !config.model_allowed(alias) {
                bail!("worker_model `{alias}` is filtered out by models_filter");
            }
            let mut model = config
                .resolve_for(Some(alias), Surface::Subagent)
                .map_err(|error| anyhow!("invalid worker_model: {error:#}"))?;
            let efforts = config.efforts(alias);
            if let Some(value) = &config.worker_effort {
                if !efforts.contains(value) {
                    bail!(
                        "worker_effort `{value}` is unavailable for `{alias}`; choose from {}",
                        efforts.join(", ")
                    );
                }
                model.thinking = Thinking::parse(value);
            }
            let client = Client::for_surface(model, Surface::Subagent)?;
            return Ok(Self::Model {
                client: Rc::new(client),
                efforts,
            });
        }
        let Some(value) = &config.worker_effort else {
            return Ok(Self::Inherit);
        };
        let compatible: HashSet<_> = config
            .models
            .keys()
            .filter(|alias| {
                config.model_allowed(alias)
                    && config.model_supports(alias, Surface::Subagent)
                    && config.efforts(alias).contains(value)
            })
            .cloned()
            .collect();
        if compatible.is_empty() {
            bail!("worker_effort `{value}` is unavailable for any allowed subagent model");
        }
        Ok(Self::Effort {
            thinking: Thinking::parse(value),
            compatible,
        })
    }

    pub(super) fn fresh(&self, parent: &Client) -> Result<Option<Rc<Client>>> {
        let thinking = match self {
            Self::Inherit => return Ok(None),
            Self::Model { client, .. } if client.model.alias != parent.model.alias => {
                return Ok(Some(client.clone()));
            }
            Self::Model { client, .. } => &client.model.thinking,
            Self::Effort {
                thinking,
                compatible,
            } => {
                if !compatible.contains(&parent.model.alias) {
                    bail!(
                        "worker_effort `{}` is unavailable for `{}`",
                        thinking.label(),
                        parent.model.alias
                    );
                }
                thinking
            }
        };
        parent
            .model
            .capabilities
            .validate_thinking(&parent.model.alias, thinking)?;
        let mut client = parent.clone().with_surface(Surface::Subagent);
        client.model.thinking = thinking.clone();
        Ok(Some(Rc::new(client)))
    }
}
