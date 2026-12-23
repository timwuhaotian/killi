use super::*;

pub(crate) fn task_agent(
    aside: &Aside,
    here: Option<Rc<live::Here>>,
    sink: Sink,
    number: usize,
) -> Result<Agent> {
    let Some(client) = aside.client.clone() else {
        bail!("this session hasn't asked its model anything yet, so it can't take a task");
    };
    let Some(settings) = aside.settings.clone() else {
        bail!("this session hasn't loaded its settings yet, so it can't take a task");
    };
    let Some(ctx) = aside.ctx.upgrade() else {
        bail!("this session's tools are gone, so it can't take a task");
    };

    let system = aside
        .messages
        .upgrade()
        .and_then(|history| history.first().cloned())
        .and_then(|message| message["content"].as_str().map(str::to_string))
        .unwrap_or_default();

    let session = Session::task(&ctx.spill_dir, number)?;
    let controls = Controls {
        steer: Rc::default(),

        plan: Rc::default(),
        swarm: Rc::default(),

        verbosity: Rc::default(),
        mode: Rc::default(),
        skydive: Rc::default(),
        goal: Rc::default(),
        interactive: false,
        aside: Rc::default(),

        here,
        peer_notes: Rc::default(),
        background: Rc::default(),
    };
    let settings = Settings {
        peer_task: true,
        ..(*settings).clone()
    };
    let mut agent = Agent::begin(
        (*client).clone(),
        &ctx.cwd,
        &system,
        (*aside.tools).clone(),
        settings,
        controls,
        sink,
        session,
    )?;

    agent.backup = aside.backup.clone();
    agent.cache_key = aside.cache_key.clone();
    Ok(agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_agent_needs_a_conversation_to_copy() {
        let aside = Aside::default();
        let why = match task_agent(&aside, None, Rc::new(|_| {}), 1) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("no client, no task agent"),
        };
        assert!(why.contains("hasn't asked its model"), "{why}");
    }
}
