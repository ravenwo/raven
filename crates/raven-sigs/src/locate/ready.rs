//! `READY`, which Phoenix's session parses itself, past the gateway registry.

use crate::{
    Found,
    index::{Func, Index, Op, Reg, Value, flow},
};

/// How many instructions open a READY caller before what tells it apart.
const HEAD: usize = 48;

/// `serde_json::from_slice::<Ready>`, `fn(out, &mut SliceRead)`, the first
/// call of the `READY` handler `ready`. The session's handler and its text
/// parse call it too.
pub fn ready_parse<'ix>(ix: &'ix Index<'ix>, ready: usize) -> Found<Func<'ix>> {
    let first = *ix
        .func(ready)?
        .calls()
        .first()
        .ok_or_else(|| format!("READY handler at {ready:#x} makes no call"))?;
    let parse = ix.func(first)?;
    let payload = ix.isa.slot_arg(0).ok_or("no payload argument register")?;
    if let Some((_, Some(inner))) = session_reads(ix, &parse, payload) {
        return ix.func(inner);
    }
    let callers = parse.callers().len();
    if callers < 3 {
        return Err(format!(
            "READY's first call at {first:#x} has {callers} callers, too few for its parse"
        ));
    }
    Ok(parse)
}

/// `serde_json::from_slice::<ReadySupplemental>`, `fn(out, ptr, len) -> out`.
///
/// It is the `READY_SUPPLEMENTAL` handler's first call, which stores the text
/// it takes into its reader as it opens. Phoenix's session calls it on the
/// gateway frame too and never passes the event through the registry.
pub fn supplemental_text(ix: &Index<'_>, handler: usize) -> Found<usize> {
    let ptr = ix.isa.slot_arg(0).ok_or("no text argument register")?;
    let len = ix.isa.slot_arg(1).ok_or("no length argument register")?;
    let first = *ix
        .func(handler)?
        .calls()
        .first()
        .ok_or_else(|| format!("READY_SUPPLEMENTAL handler at {handler:#x} makes no call"))?;
    if !stores_text(&ix.func(first)?, ptr, len) {
        return Err(format!(
            "READY_SUPPLEMENTAL handler's first call at {first:#x} takes no text"
        ));
    }
    Ok(first)
}

/// The session's READY parse for text under 2 MB, `fn(out, ptr, len) -> out`:
/// the caller of [`ready_parse`] that stores the text it takes into its reader
/// as it opens.
pub fn ready_text(ix: &Index<'_>, parse: &Func<'_>) -> Found<usize> {
    let ptr = ix.isa.slot_arg(0).ok_or("no text argument register")?;
    let len = ix.isa.slot_arg(1).ok_or("no length argument register")?;
    parse
        .callers()
        .filter(|func| stores_text(func, ptr, len))
        .one("READY text parse")
        .map(|func| func.start)
}

pub fn text_absent(ix: &Index<'_>, parse: &Func<'_>) -> bool {
    let Some(payload) = ix.isa.slot_arg(0) else {
        return false;
    };
    let callers = parse.callers();
    !callers.is_empty()
        && callers
            .iter()
            .all(|func| session_reads(ix, func, payload).is_some())
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ReadySession {
    pub func: usize,
    pub kind: usize,
    pub raw_kind: u8,
    pub raw: usize,
    pub raw_len: usize,
}

pub fn ready_session(ix: &Index<'_>, parse: &Func<'_>) -> Found<ReadySession> {
    let payload = ix.isa.slot_arg(0).ok_or("no payload argument register")?;
    let found = parse
        .callers()
        .iter()
        .filter_map(|func| session_reads(ix, func, payload))
        .map(|(session, _)| session)
        .collect::<Vec<_>>();
    crate::one("READY session", &found)
}

fn session_reads(
    ix: &Index<'_>,
    func: &Func<'_>,
    payload: Reg,
) -> Option<(ReadySession, Option<usize>)> {
    let mut byte = None::<(Reg, isize)>;
    let mut check = None::<(isize, u64)>;
    let mut words = Vec::<isize>::new();
    let mut parse = None::<usize>;
    flow::follow(ix.isa, &func.head(HEAD), payload, |step, holds| {
        match (step.op, check) {
            (Op::Call(target), Some(_)) if parse.is_none() => parse = Some(target),
            (
                Op::CmpMem {
                    base,
                    offset,
                    size: 1,
                    value,
                },
                None,
            ) if holds(base) => check = Some((offset, value)),
            (
                Op::Load {
                    reg,
                    base,
                    offset,
                    size: 1,
                },
                None,
            ) if holds(base) => byte = Some((reg, offset)),
            (Op::Cmp { reg, value }, None) => {
                check = byte
                    .filter(|&(loaded, _)| loaded == reg)
                    .map(|(_, offset)| (offset, value));
            }
            (
                Op::Load {
                    base,
                    offset,
                    size: 8,
                    ..
                },
                Some(_),
            ) if holds(base) => words.push(offset),
            (
                Op::LoadPair {
                    base,
                    offset,
                    size: 8,
                    ..
                },
                Some(_),
            ) if holds(base) => words.extend([offset, offset + 8]),
            _ => {}
        }
    });
    let (kind, raw_kind) = check?;
    let raw = *words.iter().find(|&&word| words.contains(&(word + 8)))?;
    let session = ReadySession {
        func: func.start,
        kind: usize::try_from(kind).ok()?,
        raw_kind: u8::try_from(raw_kind).ok()?,
        raw: usize::try_from(raw).ok()?,
        raw_len: usize::try_from(raw + 8).ok()?,
    };
    Some((session, parse))
}

/// The session's READY handler and the gateway frame's text accessor it reads
/// READY's text through.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ReadySource {
    /// The handler, a future's poll `fn(out, self, cx) -> out` that passes the
    /// text to [`ready_text`].
    pub handler: usize,
    /// `fn(&Arc<Frame>) -> &str`. Discord reads READY's text through it again
    /// after the parse to hydrate guilds from the spans the parse recorded.
    pub text: usize,
}

/// The caller of [`ready_text`] at `text` and the call whose result it passes
/// as the text.
pub fn ready_source(ix: &Index<'_>, text: usize) -> Found<ReadySource> {
    let ptr = ix.isa.slot_arg(0).ok_or("no text argument register")?;
    let ret = ix.isa.ret();
    let mut found = Vec::new();
    for site in ix.call_sites(text) {
        let Some(caller) = ix.function(site) else {
            continue;
        };
        let steps = caller.steps();
        let Some(at) = steps.iter().position(|step| step.at == site) else {
            continue;
        };
        let Some(call) = steps[..at].iter().rposition(flow::calls) else {
            continue;
        };
        let Op::Call(source) = steps[call].op else {
            continue;
        };
        let mut fed = false;
        flow::follow(ix.isa, &steps[call + 1..=at], ret, |step, holds| {
            if step.at == site {
                fed = holds(ptr);
            }
        });
        if fed {
            found.push((caller.start, source));
        }
    }
    let (handler, text) = crate::only(found, "READY text source")?;
    Ok(ReadySource { handler, text })
}

/// Whether `func` stores `ptr` and `len` as it got them to adjacent words.
fn stores_text(func: &Func<'_>, ptr: Reg, len: Reg) -> bool {
    let mut live = 1_u32 << ptr | 1 << len;
    let mut stored = Vec::<(Reg, Reg, isize)>::new();
    for step in func.head(HEAD) {
        let mut store = |value: Reg, base: Reg, offset: isize| {
            if live & 1 << value != 0 {
                stored.push((value, base, offset));
            }
        };
        match step.op {
            Op::Store {
                value: Value::Reg(value),
                base,
                offset,
                size: 8,
            } => store(value, base, offset),
            Op::StorePair {
                values: [first, second],
                base,
                offset,
                size: 8,
            } => {
                store(first, base, offset);
                store(second, base, offset + 8);
            }
            _ => {}
        }
        live &= !step.writes;
    }
    stored
        .iter()
        .any(|&(value, base, offset)| value == ptr && stored.contains(&(len, base, offset + 8)))
}
