//! Coordinate transfer prompts and flags; refspec policy belongs to repository.
use super::{Application, Error, Menu, PromptParams, Result, Term};

impl Application {
    pub(super) fn transfer(
        &mut self,
        term: &mut Term,
        target: crate::repository::network::TransferTarget,
        push: bool,
    ) -> Result<()> {
        let resolved = target
            .resolve(self.context().repository())
            .map_err(Error::MutationRejected)?;
        let remote = match resolved
            .remote(self.context().repository(), push)
            .map_err(Error::MutationRejected)?
        {
            Some(remote) => remote,
            None => self.prompt(
                term,
                &PromptParams {
                    prompt: "Select remote for branch transfer",
                    ..Default::default()
                },
            )?,
        };
        let mut cmd = resolved
            .command(self.context().repository(), &remote, push)
            .map_err(Error::MutationRejected)?;
        let menu = if push { Menu::Push } else { Menu::Fetch };
        if let Some(pending) = self.view_model.pending_menu()
            && pending.menu == menu
        {
            // Flags precede the `-- remote refspec` arguments.
            let args: Vec<_> = cmd.get_args().map(|a| a.to_os_string()).collect();
            cmd = std::process::Command::new("git");
            cmd.arg(&args[0]).args(pending.args()).args(&args[1..]);
        }
        self.run_cmd_async(term, &[], cmd)
    }
}
