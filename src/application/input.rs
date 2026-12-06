use super::{Application, Duration, Event, KeyCode, MouseEvent, Op, Result, Term};

impl Application {
    pub(crate) fn handle_scroll_burst(
        &mut self,
        term: &mut Term,
        mouse: MouseEvent,
    ) -> Result<Option<Event>> {
        self.handle_event(term, Event::Mouse(mouse))?;
        let deadline = std::time::Instant::now() + Duration::from_millis(4);
        for _ in 1..64 {
            if std::time::Instant::now() >= deadline {
                break;
            }
            let Some(next) = term.try_read_event()? else {
                break;
            };
            if matches!(&next, Event::Mouse(next) if *next == mouse) {
                self.handle_event(term, next)?;
            } else {
                return Ok(Some(next));
            }
        }
        Ok(None)
    }

    pub fn handle_event(&mut self, term: &mut Term, event: Event) -> Result<()> {
        if matches!(&event, Event::Key(key) if key.code == KeyCode::Esc)
            && self.pending_file_action.take().is_some()
        {
            self.display_info("Pending file action cancelled");
            self.stage_redraw();
            return Ok(());
        }
        let commands = self.tui.handle_event(term, &mut self.view_model, event)?;
        let dispatched = !commands.is_empty();
        for command in commands {
            let menu = matches!(command.op, Op::OpenMenu(_));
            self.handle_op(command.op, term)?;
            if menu {
                self.view_model
                    .remember_workflow_parent(command.workflow_parent);
            }
        }
        if dispatched {
            self.stage_redraw();
        }
        Ok(())
    }
}
