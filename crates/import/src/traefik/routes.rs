use super::{Context, entry::EntryPoint, router::Router};
use crate::{
    Level::{LeftOut, NotNeeded},
    arrange::{Answer, Candidate, arrange, covering},
};

/// Asks the routers in the order of their priority what they do with requests for a host.
pub fn convert<'a>(
    context: &mut Context<'a>,
    entry: &EntryPoint<'a>,
    host: &str,
    routers: &[&Router<'a>],
) -> Answer {
    let mut candidates = Vec::new();
    let mut doubts = Vec::new();
    let cases = routers.iter().flat_map(|router| {
        let cases = router.cases.iter().filter(|case| case.is_for(host));
        cases.map(move |case| (*router, case))
    });
    for (router, case) in cases {
        let name = format!("{:?}", router.name);
        if let Some(first) = covering(&candidates, &case.path) {
            if std::ptr::eq(first.place, router.node) {
                continue;
            }
            if first.priority == router.priority {
                let message = format!("{} has the same priority for {host:?}", first.name);
                doubts.push(context.notes.doubt(router.node, &message));
            } else {
                router.node.use_all();
                let message = format!("{} always comes first for {host:?}", first.name);
                context.notes.add(NotNeeded, router.node, message);
            }
            continue;
        }
        let first_note = context.notes.count();
        let result = match case.is_partial {
            true => None,
            false => match router.convert(context, entry, host) {
                Ok(result) => Some(result),
                Err((place, message)) => {
                    place.use_all();
                    router.node.use_all();
                    context.notes.add(LeftOut, place, message);
                    context.notes.only_left_out_since(first_note);
                    None
                }
            },
        };
        candidates.push(Candidate {
            place: router.node,
            name,
            path: case.path.clone(),
            is_partial: case.is_partial,
            priority: router.priority,
            result,
        });
    }
    let mut answer = arrange(&mut context.notes, host, &candidates);
    answer.doubts.extend(doubts);
    answer
}
