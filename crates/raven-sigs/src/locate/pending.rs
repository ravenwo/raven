use crate::{
    Found,
    index::{Func, Index},
};

const KEY: &[u8] = b"libdiscord.pending_message_actions";
const SAVE: &[u8] = b"pending message actions";
const ENDPOINTS: &str = "http/src/endpoints.rs";
const MESSAGES: &str = "client/src/ops/messages.rs";
const REFUSED: &[u8] = b"a pending message edit or delete was refused";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingDelete {
    pub record: usize,
    pub remove: usize,
    pub replay_remove: Option<usize>,
}

pub fn pending_delete(ix: &Index<'_>) -> Found<PendingDelete> {
    let keyed = key_users(ix);
    let save = keyed
        .iter()
        .filter(|func| names(ix, func, SAVE))
        .copied()
        .collect::<Vec<_>>();
    let [save] = save[..] else {
        return Err(format!("pending actions save matched {} times", save.len()));
    };
    let mut load = keyed
        .iter()
        .filter(|func| func.start != save.start)
        .copied()
        .collect::<Vec<_>>();
    if load.len() > 1 {
        let starts = keyed.iter().map(|func| func.start).collect::<Vec<_>>();
        load.retain(|func| {
            !func
                .calls()
                .iter()
                .any(|callee| *callee != func.start && starts.contains(callee))
        });
    }
    let [load] = load[..] else {
        return Err(format!("pending actions load matched {} times", load.len()));
    };
    let both = load.flat_callers().and(&save.flat_callers());
    let starts = both.iter().map(|func| func.start).collect::<Vec<_>>();
    let routed = ix
        .source(ENDPOINTS)
        .iter()
        .map(|func| func.start)
        .collect::<Vec<_>>();
    let record = both
        .filter(|func| {
            let callers = func.flat_callers();
            !func.calls().iter().any(|callee| starts.contains(callee))
                && callers.iter().any(|caller| routed.contains(&caller.start))
                && !callers.iter().any(|caller| starts.contains(&caller.start))
        })
        .one("pending action record")?;

    let replay = ix.literal(REFUSED).one("pending action replay")?;
    let replayed = replay.calls();
    let mut steps = record
        .flat_callers()
        .iter()
        .flat_map(Func::calls)
        .collect::<Vec<_>>();
    steps.sort_unstable();
    steps.dedup();
    let messages = ix
        .source(MESSAGES)
        .iter()
        .map(|func| func.start)
        .collect::<Vec<_>>();
    let mut removes = steps
        .iter()
        .filter_map(|&step| ix.func(step).ok())
        .flat_map(|step| step.calls())
        .filter(|callee| replayed.contains(callee) && messages.contains(callee))
        .filter(|&callee| {
            ix.func(callee).is_ok_and(|func| {
                let callers = func.callers();
                callers.len() == 2
                    && callers.iter().any(|caller| caller.start == replay.start)
                    && callers
                        .iter()
                        .all(|caller| caller.start == replay.start || steps.contains(&caller.start))
            })
        })
        .collect::<Vec<_>>();
    removes.sort_unstable();
    removes.dedup();
    if removes.is_empty() {
        removes = confirmed_removes(ix, &replay, &replayed, &messages, &steps);
    }
    let remove = match removes[..] {
        [remove] => remove,
        [] => match wrapped_removes(ix, &replay, &messages, &steps)[..] {
            [wrapper] => wrapper,
            [] => {
                return Ok(PendingDelete {
                    record: record.start,
                    remove: 0,
                    replay_remove: None,
                });
            }
            ref more => {
                return Err(format!(
                    "pending delete removal wrapper matched {} times",
                    more.len()
                ));
            }
        },
        _ => {
            return Err(format!(
                "pending delete removal matched {} times",
                removes.len()
            ));
        }
    };
    let replay_remove = replay_copy(ix, &replay, &replayed, &messages, remove)?;
    Ok(PendingDelete {
        record: record.start,
        remove,
        replay_remove,
    })
}

fn wrapped_removes(
    ix: &Index<'_>,
    replay: &Func<'_>,
    messages: &[usize],
    steps: &[usize],
) -> Vec<usize> {
    let mut wrappers = messages
        .iter()
        .filter_map(|&callee| {
            let callers = ix.func(callee).ok()?.callers();
            let callers = callers.iter().collect::<Vec<_>>();
            let [a, b] = callers[..] else {
                return None;
            };
            let wrapper = match (a.start == replay.start, b.start == replay.start) {
                (true, false) => b,
                (false, true) => a,
                _ => return None,
            };
            (!messages.contains(&wrapper.start)
                && wrapper
                    .callers()
                    .iter()
                    .any(|caller| steps.contains(&caller.start)))
            .then_some(wrapper.start)
        })
        .collect::<Vec<_>>();
    wrappers.sort_unstable();
    wrappers.dedup();
    wrappers
}

fn confirmed_removes(
    ix: &Index<'_>,
    replay: &Func<'_>,
    replayed: &[usize],
    messages: &[usize],
    steps: &[usize],
) -> Vec<usize> {
    let mut removes = replayed
        .iter()
        .copied()
        .filter(|callee| messages.contains(callee))
        .filter(|&callee| {
            ix.func(callee).is_ok_and(|func| {
                let callers = func.callers();
                let others = callers
                    .iter()
                    .filter(|caller| caller.start != replay.start)
                    .collect::<Vec<_>>();
                callers.iter().any(|caller| caller.start == replay.start)
                    && others.iter().any(|caller| steps.contains(&caller.start))
                    && others.iter().any(|caller| !steps.contains(&caller.start))
            })
        })
        .collect::<Vec<_>>();
    removes.sort_unstable();
    removes.dedup();
    removes
}

fn replay_copy(
    ix: &Index<'_>,
    replay: &Func<'_>,
    replayed: &[usize],
    messages: &[usize],
    remove: usize,
) -> Found<Option<usize>> {
    let calls = ix.func(remove)?.calls();
    let mut copies = replayed
        .iter()
        .copied()
        .filter(|&callee| callee != remove && messages.contains(&callee))
        .filter(|&callee| {
            ix.func(callee).is_ok_and(|func| {
                let theirs = func.calls();
                func.callers()
                    .iter()
                    .all(|caller| caller.start == replay.start)
                    && theirs.len() + 1 >= calls.len()
                    && theirs.iter().all(|call| calls.contains(call))
            })
        })
        .collect::<Vec<_>>();
    copies.sort_unstable();
    copies.dedup();
    match copies[..] {
        [] => Ok(None),
        [copy] => Ok(Some(copy)),
        _ => Err(format!(
            "pending delete removal has {} replay copies",
            copies.len()
        )),
    }
}

fn key_users<'ix>(ix: &'ix Index<'ix>) -> Vec<Func<'ix>> {
    let mut found = Vec::new();
    for hit in ix.text(KEY) {
        found.extend(ix.loaders(hit..hit + 1));
        for slot in ix.strs_over(hit) {
            if slot.ptr == hit && slot.len == KEY.len() {
                found.extend(ix.loaders(slot.slot..slot.slot + 1));
            }
        }
    }
    found.sort_unstable_by_key(|func| func.start);
    found.dedup_by_key(|func| func.start);
    found
}

fn names(ix: &Index<'_>, func: &Func<'_>, needle: &[u8]) -> bool {
    ix.literal(needle)
        .iter()
        .any(|named| named.start == func.start)
}
