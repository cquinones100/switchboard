//! More of one process of the Resources view, asked for by itself
//! (`Wanted::Process`): its last two minutes, and what the kernel says of it.

use std::time::UNIX_EPOCH;

use switchboard_protocol::server::Reply;

use super::limits::Audience;
use crate::mux::procinfo;
use crate::mux::server::Server;
use crate::usage::Usage;

impl Server {
    pub(super) fn process_detail(
        &self,
        audience: Audience,
        pid: u32,
    ) -> Result<Option<Reply>, String> {
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let found = self.part::<Usage>().process(pid);
        let mut process = found.ok_or("That process has ended.")?;
        let started = procinfo::started_at(pid).and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        process.started = started.and_then(|at| i64::try_from(at.as_millis()).ok());
        process.directory = procinfo::cwd_of(pid).map(crate::paths::tilde);
        Ok(Some(Reply::Process { process }))
    }
}
