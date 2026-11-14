//! Health is an engine observation, not an inference from an open listener.
use kyubi_engine_api::*;
pub(crate) async fn read(
    engine: &dyn Look,
    caller: &Caller,
    budget: ReadBudget,
) -> Result<LookReply, Error> {
    match engine.look(caller, LookQuery::Health {}, budget).await? {
        reply @ LookReply::Health(_) => Ok(reply),
        _ => Err(Error::Unavailable),
    }
}
