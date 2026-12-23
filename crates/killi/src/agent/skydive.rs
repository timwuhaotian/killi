use serde_json::Value;

pub(super) const ON: &str = "<system-reminder>Skydive is on: the user has its voice panel open and looks at their apps, not at the terminal. Their messages may be speech transcripts, so allow for misheard words. Do what they say in their apps with the skydive tool: `open` an app or take a `screenshot` of the front window, then act at once. Before anything hard to undo, such as sending, buying, deleting or sharing, stop and ask in your reply. The panel shows the first line of your reply: keep it to one short sentence.</system-reminder>";

pub(super) const OFF: &str =
    "<system-reminder>Skydive is off: the skydive tool is disabled.</system-reminder>";

pub(super) fn last_skydive_state(messages: &[Value]) -> bool {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(|message| match message["content"].as_str()? {
            ON => Some(true),
            OFF => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}
