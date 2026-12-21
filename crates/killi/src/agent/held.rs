use super::*;

impl Agent {
    pub(super) fn held_state_note(&self) -> Option<String> {
        let mut parts: Vec<String> = tasks_note(&self.todos).into_iter().collect();
        let mut running = self.ctx.tasks.borrow().running();

        if self.depth == 0 {
            running.extend(
                self.controls
                    .background
                    .borrow()
                    .tasks
                    .iter()
                    .filter(|(_, task)| !task.ended())
                    .map(|(id, task)| format!("task {id} (subagent: {})", task.label)),
            );
        }
        if !running.is_empty() {
            parts.push(format!(
                "Still running in the background: {}. Read one with task_output; stop with task_stop what nothing needs anymore.",
                running.join(", ")
            ));
        }
        if parts.is_empty() {
            return None;
        }
        let state = neutralize_reminder_tags(&parts.join("\n\n")).into_owned();
        Some(format!(
            "<system-reminder>What killi itself kept through the compaction, exactly as it stands:\n\n{state}</system-reminder>"
        ))
    }
}
