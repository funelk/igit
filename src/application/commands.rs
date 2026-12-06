use super::{
    Application, Arc, CmdLogEntry, Command, DerefMut, Error, Menu, Op, Read, Result, RwLock, Stdio,
    Term, Write, ops,
};

pub(super) struct PendingCommand {
    handle: crate::repository::OperationHandle,
    log: Arc<RwLock<CmdLogEntry>>,
}
impl Application {
    pub(crate) fn handle_op(&mut self, op: Op, term: &mut Term) -> Result<()> {
        if op == Op::Quit
            && self.view_model.command_running()
            && (self.view_model.pages().len() == 1 || !self.view_model.config().general.legacy_ui)
        {
            self.display_info("Git operation in progress; wait for completion before quitting");
            return Ok(());
        }
        if self.page().review_target_pending()
            && matches!(
                op,
                Op::Stage
                    | Op::Unstage
                    | Op::ToggleStage
                    | Op::Discard
                    | Op::Reverse
                    | Op::Apply
                    | Op::ToggleStageHunk
                    | Op::DiscardHunk
                    | Op::ToggleStageBlock
                    | Op::DiscardBlock
            )
        {
            self.display_info("Loading the requested diff target; retry when ready");
            return Ok(());
        }
        if op == Op::ToggleWrap && !self.page().wrap_supported() {
            self.display_info("Line wrap is available for diff views");
            return Ok(());
        }
        if !matches!(op, Op::NextBlock | Op::PreviousBlock) {
            self.page_mut().cancel_review_jump();
        }
        if !self.view_model.config().general.legacy_ui && op == Op::OpenMenu(Menu::Help) {
            self.view_model.clear_prefix();
            self.close_menu();
            self.view_model.open_help();
            self.view_model.help_start();
            return Ok(());
        }
        if matches!(op, Op::TreeMode | Op::ListMode | Op::GroupFilesOnly)
            && !self.page().view_supported()
        {
            self.display_info("This group does not support file Tree/List views");
            return Ok(());
        }
        if matches!(op, Op::DiffHunks | Op::DiffFull) && !self.page().diff_mode_supported() {
            self.display_info("Diff mode is available for Staged / Unstaged groups");
            return Ok(());
        }
        if matches!(op, Op::Show | Op::ToggleSection | Op::ExpandNode)
            && matches!(
                self.page().get_selected_item().data,
                crate::view_model::document::item::ItemData::GraphMore
            )
        {
            self.page_mut().load_more_graph();
            return Ok(());
        }
        if matches!(op, Op::Show | Op::ToggleSection | Op::ExpandNode)
            && let crate::view_model::document::item::ItemData::RefsMore { group } =
                &self.page().get_selected_item().data
        {
            let group = *group;
            self.page_mut().load_more_refs(group);
            return Ok(());
        }
        let page_ref = self.page();
        let item_data = self.view_model.action_target();
        if !self.view_model.config().general.legacy_ui
            && (matches!(op, Op::Stage | Op::Unstage | Op::ToggleStage)
                || (op == Op::Discard
                    && matches!(
                        item_data,
                        crate::view_model::document::item::ItemData::Directory { .. }
                            | crate::view_model::document::item::ItemData::LazyFile { .. }
                    )))
            && (!page_ref.target_current() || !page_ref.group_loaded_nonempty())
        {
            self.display_info("Target is loading, empty, or refreshing; retry when ready");
            return Ok(());
        }
        if let crate::view_model::document::item::ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_i,
            ..
        } = item_data
            && matches!(
                op,
                Op::Stage | Op::Unstage | Op::ToggleStage | Op::Discard | Op::Reverse | Op::Apply
            )
            && diff.canonical_line(*file_i, *hunk_i, *line_i).is_none()
        {
            self.display_info("This is context outside a changed hunk");
            return Ok(());
        }
        let patch_diff = match item_data {
            crate::view_model::document::item::ItemData::ChangeBlock { diff, .. }
            | crate::view_model::document::item::ItemData::Hunk { diff, .. }
            | crate::view_model::document::item::ItemData::HunkLine { diff, .. }
                if matches!(
                    op,
                    Op::Stage
                        | Op::Unstage
                        | Op::ToggleStage
                        | Op::Discard
                        | Op::Apply
                        | Op::Reverse
                ) =>
            {
                Some(diff)
            }
            crate::view_model::document::item::ItemData::Delta { diff, .. }
                if matches!(op, Op::Discard | Op::Apply | Op::Reverse) =>
            {
                Some(diff)
            }
            _ => None,
        };
        if let Some(diff) = patch_diff
            && let Some(bg) = &page_ref.content.status()
            && !bg.cache_is_current(diff)
        {
            if matches!(
                item_data,
                crate::view_model::document::item::ItemData::Delta { .. }
            ) && let Some(key) = bg.key_for_diff(diff)
            {
                self.defer_file_action(key, op);
                return Ok(());
            }
            self.display_info("This diff is refreshing; retry the operation when it is ready");
            return Ok(());
        }
        let implementation = op.clone().implementation();

        let guard = self
            .context()
            .repository()
            .workdir()
            .and_then(|dir| item_data.write_guard(dir));
        if let Some(action) = implementation.get_action(item_data) {
            let context = ops::ActionContext { guard };
            let result = self.execute_action(action, term, &context);
            self.handle_result(result)?;
            self.view_model.finish_command();
        }

        Ok(())
    }

    pub(super) fn handle_result<T>(&mut self, result: Result<T>) -> Result<()> {
        match result {
            Ok(_) => Ok(()),
            Err(Error::NoMoreEvents) => Err(Error::NoMoreEvents),
            Err(Error::PromptAborted) => Ok(()),
            Err(error) => {
                self.view_model
                    .push_feedback(CmdLogEntry::Error(error.to_string()));

                Ok(())
            }
        }
    }

    pub(crate) fn defer_file_action(&mut self, key: crate::repository::status::FileKey, op: Op) {
        self.display_info(format!(
            "Loading {} for {}; Esc cancels",
            crate::utils::display::display_path(&key.path),
            op.as_ref()
        ));
        self.pending_file_action = Some((key, op));
    }

    pub fn close_menu(&mut self) {
        self.view_model.close_menu();
    }

    pub fn inhibit_close_menu(&mut self) {
        self.view_model.keep_menu_open();
    }

    /// Runs a `Command` and handles its output asynchronously (if async commands are enabled).
    /// Rejects admission while another captured operation is running.
    pub(crate) fn run_cmd_async(
        &mut self,
        term: &mut Term,
        input: &[u8],
        cmd: Command,
    ) -> Result<()> {
        self.run_cmd_batch_async(term, vec![(cmd, input.to_vec())])
    }

    pub(crate) fn run_cmd_batch_async(
        &mut self,
        term: &mut Term,
        commands: Vec<(Command, Vec<u8>)>,
    ) -> Result<()> {
        self.run_operation_plan(
            term,
            crate::repository::operations::OperationPlan::commands(commands),
        )
    }

    pub(crate) fn run_path_operation(
        &mut self,
        term: &mut Term,
        operation: crate::repository::operations::PathOperation,
        paths: &[std::path::PathBuf],
        context: &ops::ActionContext,
    ) -> Result<()> {
        let plan = self
            .context()
            .operations()
            .plan_paths(operation, paths)
            .map_err(Error::MutationRejected)?
            .with_guard(context.guard.clone());
        self.run_operation_plan(term, plan)
    }

    pub(crate) fn run_edit(
        &mut self,
        term: &mut Term,
        request: &crate::repository::operations::EditRequest,
        context: &ops::ActionContext,
    ) -> Result<()> {
        let plan = self
            .context()
            .operations()
            .plan_edit(request)
            .map_err(Error::MutationRejected)?
            .with_guard(context.guard.clone());
        self.run_operation_plan(term, plan)
    }

    pub(crate) fn run_patch_edit(
        &mut self,
        term: &mut Term,
        source: &crate::repository::diff::SourceDiff,
        selection: &crate::repository::operations::PatchSelection,
        operation: crate::repository::operations::PatchOperation,
        context: &ops::ActionContext,
    ) -> Result<()> {
        let plan = self
            .context()
            .operations()
            .plan_patch(source, selection, operation)
            .map_err(Error::MutationRejected)?
            .with_guard(context.guard.clone());
        self.run_operation_plan(term, plan)
    }

    pub(crate) fn run_operation_plan(
        &mut self,
        term: &mut Term,
        mut plan: crate::repository::operations::OperationPlan,
    ) -> Result<()> {
        let commands = &mut plan.commands;
        let (cmd, _) = commands
            .first_mut()
            .ok_or_else(|| Error::MutationRejected("Empty Git operation".into()))?;
        cmd.env("CLICOLOR_FORCE", "1"); // No guarantee, but modern tools seem to implement this

        if self.context().operations().is_running() {
            return Err(Error::CmdAlreadyRunning);
        }

        self.context().bind_command(cmd);

        let log = self.view_model.log_command(cmd);
        if commands.len() > 1 {
            let planned = commands
                .iter()
                .map(|(cmd, _)| crate::view_model::feedback::command_args(cmd))
                .collect::<Vec<_>>()
                .join(" → ");
            if let CmdLogEntry::Cmd { args, .. } = &mut *log.write().unwrap() {
                *args = planned.into();
            }
        }
        self.draw(term)?;
        for (command, _) in commands.iter_mut() {
            command.env("CLICOLOR_FORCE", "1");
            self.context().bind_command(command);
        }
        let handle = self
            .context()
            .operations()
            .execute(plan)
            .map_err(Error::MutationRejected)?;
        self.pending_command = Some(PendingCommand { handle, log });
        self.view_model.suspend_status_reads()?;

        if !self.enable_async_cmds {
            self.await_pending_cmd()?;
            self.handle_pending_cmd()?;
        }

        Ok(())
    }

    pub(crate) fn run_worktree_stash(
        &mut self,
        term: &mut Term,
        message: String,
        include_untracked: bool,
        include_ignored: bool,
    ) -> Result<()> {
        if self.context().operations().is_running() {
            return Err(Error::CmdAlreadyRunning);
        }
        let mut description = Command::new("git");
        description.args(["stash", "push"]);
        if include_ignored {
            description.arg("--all");
        } else if include_untracked {
            description.arg("--include-untracked");
        }
        if !message.is_empty() {
            description.args(["--message", &message]);
        }
        let log = self.view_model.log_command(&description);
        self.draw(term)?;
        let handle = self
            .context()
            .operations()
            .submit(crate::repository::OperationRequest::StashWorktree {
                message,
                include_untracked,
                include_ignored,
            })
            .map_err(|error| Error::MutationRejected(error.to_string()))?;
        self.pending_command = Some(PendingCommand { handle, log });
        self.view_model.suspend_status_reads()?;
        if !self.enable_async_cmds {
            self.await_pending_cmd()?;
            self.handle_pending_cmd()?;
        }
        Ok(())
    }

    pub(super) fn await_pending_cmd(&mut self) -> Result<()> {
        if let Some(pending) = &mut self.pending_command {
            pending.handle.wait_ready();
        }
        Ok(())
    }

    pub(super) fn handle_pending_cmd(&mut self) -> Result<()> {
        let Some(pending) = &mut self.pending_command else {
            return Ok(());
        };
        let output = match pending.handle.try_result() {
            Ok(None) => return Ok(()),
            Ok(Some(output)) => Ok(output),
            Err(error) => Err(error.to_string()),
        };
        let log = self.pending_command.take().unwrap().log;
        let result = write_child_output_to_log(&log, output);
        self.view_model.resume_status_reads();
        self.update_pages(true)?;
        result
    }

    pub(crate) fn run_cmd_interactive(&mut self, term: &mut Term, mut cmd: Command) -> Result<()> {
        cmd.env("CLICOLOR_FORCE", "1"); // No guarantee, but modern tools seem to implement this

        if self.context().operations().is_running() {
            return Err(Error::CmdAlreadyRunning);
        }

        self.context().bind_command(&mut cmd);

        self.view_model.log_command_output(&cmd, "\n".into());
        self.redraw_now(term)?;

        eprint!("\r");

        let _permit = self
            .context()
            .operations()
            .begin_interactive()
            .map_err(Error::MutationRejected)?;
        cmd.stderr(Stdio::piped());
        // Always restore the terminal after a fallible takeover step, including
        // spawn/read failures. Retain bounded output while still draining pipes.
        let execution = (|| -> Result<_> {
            term.reset_term_stay_on_alt_screeen(self.view_model.config())
                .map_err(Error::Term)?;
            let mut child = cmd.spawn().map_err(Error::SpawnCmd)?;
            drop(child.stdin.take());
            let mut stderr = RetainedOutput(Vec::new());
            if let Err(error) = tee(
                child.stderr.as_mut(),
                &mut [&mut std::io::stderr(), &mut stderr],
            ) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Term(error));
            }
            let status = child.wait().map_err(Error::CouldntAwaitCmd)?;
            Ok((status, stderr.0))
        })();
        let restored = term
            .setup_term(self.view_model.config())
            .map_err(Error::Term);
        self.tui.invalidate();
        let (status, stderr) = execution?;
        restored?;
        let out_utf8 = String::from_utf8_lossy(&strip_ansi_escapes::strip(stderr))
            .into_owned()
            .into();

        self.view_model.clear_feedback();
        self.view_model.log_command_output(&cmd, out_utf8);

        term.clear().map_err(Error::Term)?;
        self.update_pages(true)?;

        if !status.success() {
            return Err(Error::CmdBadExit(
                format!(
                    "{} {}",
                    cmd.get_program().to_string_lossy(),
                    cmd.get_args()
                        .map(|arg| arg.to_string_lossy())
                        .collect::<String>()
                ),
                status.code(),
            ));
        }

        Ok(())
    }
}
fn tee(maybe_input: Option<&mut impl Read>, outputs: &mut [&mut dyn Write]) -> std::io::Result<()> {
    let Some(input) = maybe_input else {
        return Ok(());
    };

    let mut buf = [0u8; 1024];

    loop {
        let num_read = input.read(&mut buf)?;
        if num_read == 0 {
            break;
        }

        let buf = &buf[..num_read];
        for output in &mut *outputs {
            output.write_all(buf)?;
        }
    }

    Ok(())
}

fn write_child_output_to_log(
    log: &Arc<RwLock<CmdLogEntry>>,
    result: Result<crate::repository::git::mutation::CommandOutput, String>,
) -> Result<()> {
    let mut log = log.write().unwrap();
    let CmdLogEntry::Cmd { args, out: out_log } = log.deref_mut() else {
        unreachable!();
    };
    let output = match result {
        Ok(output) => output,
        Err(error) => {
            *out_log = Some(error.clone().into());
            return Err(Error::MutationRejected(error));
        }
    };
    let failed = output
        .steps
        .iter()
        .find(|step| !step.status.success())
        .map(|step| step.command.clone());
    let mut bytes = Vec::new();
    if output.steps.len() > 1 {
        for (index, step) in output.steps.iter().enumerate() {
            bytes.extend_from_slice(
                format!("[{}] {}: {}\n", index + 1, step.command, step.status).as_bytes(),
            );
        }
    }
    bytes.extend(output.stderr);
    bytes.extend(output.stdout);
    if output.truncated {
        bytes.extend_from_slice(b"\n[Output truncated at configured retention limit; command pipes were fully drained]\n");
    }
    *out_log = Some(String::from_utf8_lossy(&bytes).to_string().into());
    if !output.status.success() {
        return Err(Error::CmdBadExit(
            failed.unwrap_or_else(|| args.to_string()),
            output.status.code(),
        ));
    }
    Ok(())
}

struct RetainedOutput(Vec<u8>);
impl Write for RetainedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let keep = bytes
            .len()
            .min((1024 * 1024usize).saturating_sub(self.0.len()));
        self.0.extend_from_slice(&bytes[..keep]);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, CmdLogEntry, Command, RwLock, write_child_output_to_log};
    #[test]
    fn batch_failure_reports_the_actual_step_and_retains_prior_step_identity() {
        let mut first = Command::new("git");
        first.arg("--version");
        let mut failed = Command::new("git");
        failed.arg("--igit-invalid-option");
        let log = Arc::new(RwLock::new(CmdLogEntry::Cmd {
            args: "git --version → git --igit-invalid-option".into(),
            out: None,
        }));
        let output = crate::repository::git::mutation::execute_batch(
            vec![(first, vec![]), (failed, vec![])],
            None,
            1024,
        )
        .unwrap();
        assert_eq!(output.steps.len(), 2);
        assert!(output.steps[0].status.success());
        assert!(!output.steps[1].status.success());
        let error = write_child_output_to_log(&log, Ok(output))
            .unwrap_err()
            .to_string();
        assert!(error.contains("git --igit-invalid-option"), "{error}");
        if let CmdLogEntry::Cmd { out: Some(out), .. } = &*log.read().unwrap() {
            assert!(out.contains("[1] git --version"));
            assert!(out.contains("[2] git --igit-invalid-option"));
        } else {
            panic!("missing step log")
        }
    }
}
