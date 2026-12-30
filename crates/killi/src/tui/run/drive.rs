use super::super::*;
use crate::snapshot::{Cancel, Taken};

#[allow(clippy::too_many_arguments)]
pub(in crate::tui) async fn prompt_turn(
    app: &mut App,
    agent: &mut Agent,
    snapshots: &mut Snapshots,
    keys: &mut EventStream,
    rx: &mut mpsc::UnboundedReceiver<Event>,
    shown: &str,
    prompt: &str,
    images: &[Image],
) -> Result<()> {
    app.begin_turn(shown, images);
    app.draw()?;
    app.peer_tells = 0;

    if app.scheduled.is_none() {
        app.wakes = 0;
        app.wake_held = false;
    }
    app.undo_wake = false;
    drive_turn(
        app,
        agent,
        snapshots,
        keys,
        rx,
        shown,
        TurnStart::Prompt(prompt, images),
    )
    .await
}

pub(in crate::tui) async fn wake_turn(
    app: &mut App,
    agent: &mut Agent,
    snapshots: &mut Snapshots,
    keys: &mut EventStream,
    rx: &mut mpsc::UnboundedReceiver<Event>,
) -> Result<()> {
    app.wakes += 1;
    app.undo_wake = true;
    app.drop_suggestion();
    app.notice("Background work ended; the agent reads its report.");
    app.begin_busy();
    app.draw()?;
    drive_turn(
        app,
        agent,
        snapshots,
        keys,
        rx,
        "background work ended",
        TurnStart::Wake,
    )
    .await
}

pub(in crate::tui) async fn goal_turn(
    app: &mut App,
    agent: &mut Agent,
    snapshots: &mut Snapshots,
    keys: &mut EventStream,
    rx: &mut mpsc::UnboundedReceiver<Event>,
) -> Result<()> {
    app.wakes = 0;
    app.wake_held = false;
    app.undo_wake = false;
    app.drop_suggestion();
    app.begin_busy();
    app.draw()?;
    drive_turn(
        app,
        agent,
        snapshots,
        keys,
        rx,
        "goal resumed",
        TurnStart::Goal,
    )
    .await
}

async fn drive_turn(
    app: &mut App,
    agent: &mut Agent,
    snapshots: &mut Snapshots,
    keys: &mut EventStream,
    rx: &mut mpsc::UnboundedReceiver<Event>,
    shown: &str,
    start_kind: TurnStart<'_>,
) -> Result<()> {
    app.undo_warned = false;
    app.live_turn(Some(shown));
    let before = Totals::of(agent);
    let taken = snapshots.taken();

    let ended = if let Some(work) = snapshots.start_take() {
        let snapshotting = app.snapshotting.clone();
        snapshotting.set(true);
        app.snapshot_seq += 1;
        let cancel = work.canceler();

        let _give_up = GiveUp(cancel.clone());
        let (snap_tx, snap_rx) = oneshot::channel();
        agent.set_snapshot_wait(snap_rx);
        let mut snap = Some(tokio::task::spawn_blocking(move || work.run()));
        let mut snap_tx = Some(snap_tx);
        let ended = {
            let turn = run_turn(app, keys, rx, start(agent, start_kind));
            tokio::pin!(turn);
            loop {
                tokio::select! {
                    ended = &mut turn => break ended,
                    joined = async { snap.as_mut().expect("the snapshot runs").await }, if snap.is_some() => {
                        snap = None;
                        snapshotting.set(false);
                        snapshots.commit_take(task_result(joined));
                        if let Some(tx) = snap_tx.take() {
                            let _ = tx.send(());
                        }
                    }
                }
            }
        };

        let failed = || anyhow::anyhow!("the turn failed before it finished");
        let finished = match (&ended, snap) {
            (Ok(_), Some(snap)) => Some(finish_snapshot(app, keys, snap, &cancel).await),
            (Err(_), Some(_)) => Some(Ok(Err(failed()))),
            (_, None) => None,
        };
        snapshotting.set(false);
        match finished {
            Some(Ok(tree)) => snapshots.commit_take(tree),
            Some(Err(e)) => {
                snapshots.commit_take(Err(failed()));

                report(TermState::Idle, "");
                return Err(e);
            }
            None => {}
        }
        ended?
    } else {
        run_turn(app, keys, rx, start(agent, start_kind)).await?
    };
    if matches!(ended, Ended::Interrupted) && app.take_back(agent)? {
        app.wake_held = true;

        snapshots.forget_after(taken);
        app.live_turn(None);

        report(TermState::Idle, "");
        return Ok(());
    }
    if let Some(why) = &snapshots.skipped {
        app.notice(why);
    }
    let completed = matches!(ended, Ended::Done(Ok((_, Stop::Completed))));

    let answered = matches!(ended, Ended::Done(Ok(_)));
    let failed_on = match &ended {
        Ended::Done(Err(error)) => Some(first_line(&gist(&format!("{error:#}")), 200)),
        _ => None,
    };

    agent.count_cut_off();
    let after = Totals::of(agent);
    app.finish_turn(agent, ended, before, after);
    app.live_turn(None);
    if !app.controls.peer_notes.borrow().is_empty() {
        app.notice("A message from another session came as the turn ended; the agent gets it with your next prompt.");
    }
    match failed_on {
        Some(error) => agent.recover_failed(&error)?,
        None if !matches!(app.last_end, Some(LastEnd::Done)) => agent.recover()?,
        None => {}
    }
    let goal_active = agent
        .goal()
        .is_none_or(|goal| goal.status == crate::goal::GoalStatus::Working);
    if goal_active
        && app.skydive.is_none()
        && wants_recap(
            app.auto_recap,
            completed,
            Totals::of(agent).tool_calls - before.tool_calls,
        )
    {
        app.recap = Some(Box::pin(app.controls.aside.borrow().recap()));
    }
    if answered && goal_active {
        app.ask_suggestion();
    }
    Ok(())
}

fn task_result<T>(joined: Result<Result<T>, tokio::task::JoinError>) -> Result<T> {
    joined
        .map_err(|e| anyhow::anyhow!("the task ended: {e}"))
        .and_then(|tree| tree)
}

pub(in crate::tui) async fn finish_snapshot<K, S>(
    app: &mut App,
    keys: &mut K,
    snap: S,
    cancel: &Cancel,
) -> Result<Result<Taken>>
where
    K: futures_util::Stream<Item = std::io::Result<TermEvent>> + Unpin,
    S: Future<Output = Result<Result<Taken>, tokio::task::JoinError>>,
{
    tokio::pin!(snap);

    app.running.clear();
    app.running.push(Running {
        id: "undo-snapshot".into(),
        icon: "◇",
        summary: SNAPSHOT_WAIT.into(),
        label: None,
        started: Instant::now(),
    });

    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(150),
        Duration::from_millis(100),
    );
    let tree = loop {
        tokio::select! {
            joined = &mut snap => break task_result(joined),
            Some(Ok(event)) = keys.next() => {
                if snapshot_key(app, event).await {
                    cancel.cancel();
                    break Err(anyhow::anyhow!("Esc ended the wait for it"));
                }
                app.draw()?;
            }
            _ = tick.tick() => {
                app.spinner += 1;
                app.draw()?;
            }
        }
    };
    app.running.clear();
    Ok(tree)
}

pub(in crate::tui) async fn wait_undo<K, S>(
    app: &mut App,
    keys: &mut K,
    undo: S,
    cancel: &Cancel,
) -> Result<Option<Result<Vec<String>>>>
where
    K: futures_util::Stream<Item = std::io::Result<TermEvent>> + Unpin,
    S: Future<Output = Result<Result<Vec<String>>, tokio::task::JoinError>>,
{
    tokio::pin!(undo);
    app.begin_busy();
    app.running.push(Running {
        id: "undo".into(),
        icon: "◇",
        summary: UNDO_WAIT.into(),
        label: None,
        started: Instant::now(),
    });
    app.draw()?;
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(150),
        Duration::from_millis(100),
    );
    let undone = loop {
        tokio::select! {
            joined = &mut undo => break Some(task_result(joined)),
            Some(Ok(event)) = keys.next() => {
                if snapshot_key(app, event).await {
                    cancel.cancel();
                    break None;
                }
                app.draw()?;
            }
            _ = tick.tick() => {
                app.spinner += 1;
                app.draw()?;
            }
        }
    };
    app.end_busy();
    Ok(undone)
}

pub(in crate::tui) async fn wait_prune<K, S>(
    app: &mut App,
    keys: &mut K,
    prune: S,
    cancel: &AtomicBool,
) -> Result<crate::session::Pruned>
where
    K: futures_util::Stream<Item = std::io::Result<TermEvent>> + Unpin,
    S: Future<Output = Result<Result<crate::session::Pruned>, tokio::task::JoinError>>,
{
    tokio::pin!(prune);
    app.begin_busy();
    app.running.clear();
    app.running.push(Running {
        id: PRUNE_WAIT_ID.into(),
        icon: "◇",
        summary: PRUNE_WAIT_LABEL.into(),
        label: None,
        started: Instant::now(),
    });
    app.draw()?;
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(150),
        Duration::from_millis(100),
    );
    let pruned = loop {
        tokio::select! {
            joined = &mut prune => break task_result(joined),
            Some(Ok(event)) = keys.next() => {
                if snapshot_key(app, event).await
                    && !cancel.swap(true, Ordering::Relaxed)
                    && let Some(running) = app.running.first_mut()
                {
                    running.summary = PRUNE_CANCEL_LABEL.into();
                }
                app.draw()?;
            }
            _ = tick.tick() => {
                app.spinner += 1;
                app.draw()?;
            }
        }
    };
    app.end_busy();
    pruned
}

struct GiveUp(Cancel);

impl Drop for GiveUp {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

const SNAPSHOT_WAIT: &str = "Finishing the undo snapshot… Esc skips it";

const UNDO_WAIT: &str = "Putting the tree back… Esc cancels";

async fn snapshot_key(app: &mut App, event: TermEvent) -> bool {
    if let TermEvent::Key(key) = &event {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let send = (key.code == KeyCode::Enter && !newline_key(key))
            || (ctrl && key.code == KeyCode::Char('s'));
        if send {
            return false;
        }
    }
    app.on_key_busy(event).await
}

type TurnRun<'a> = Pin<Box<dyn Future<Output = Result<(String, Stop)>> + 'a>>;

#[derive(Clone, Copy)]
enum TurnStart<'a> {
    Prompt(&'a str, &'a [Image]),
    Wake,
    Goal,
}

fn start<'a>(agent: &'a mut Agent, kind: TurnStart<'a>) -> TurnRun<'a> {
    match kind {
        TurnStart::Prompt(prompt, images) => Box::pin(agent.run(prompt, images)),
        TurnStart::Wake => Box::pin(agent.wake()),
        TurnStart::Goal => Box::pin(agent.continue_goal()),
    }
}

pub(in crate::tui) fn wants_recap(on: bool, completed: bool, tool_calls: u32) -> bool {
    on && completed && tool_calls > 0
}

pub(in crate::tui) fn flush_recap(app: &mut App, agent: &mut Agent) {
    if let Some(text) = app.recap_unsaved.clone()
        && agent.record_recap(&text).is_ok()
    {
        app.recap_unsaved = None;
    }
}
