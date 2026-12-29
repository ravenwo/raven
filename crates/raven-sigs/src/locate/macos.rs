use raven_hook::arm64::Insn;

use crate::{
    Found,
    index::{Index, Native, Op},
    one,
};

pub const RELAUNCH_SCRIPT: &[u8] =
    br#"while kill -0 "$0" 2>/dev/null; do sleep 0.2; done; /usr/bin/open -n "$1"; rm -rf "$2""#;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum Relaunch {
    Script(usize),
    Helper(usize),
}

pub fn relaunch(ix: &Index<'_>) -> Found<Relaunch> {
    if let Ok(script) = one("relaunch script", &ix.text(RELAUNCH_SCRIPT)) {
        return Ok(Relaunch::Script(script));
    }
    one(
        "relaunch helper",
        &ix.text(b"the relaunch helper only waits for the process that starts it"),
    )
    .map(Relaunch::Helper)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PagesGate {
    Func(usize),
    Loads(Vec<GateLoad>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GateLoad {
    pub at: usize,
    pub reg: u8,
}

pub fn pages_under_frame(ix: &Index<'_>) -> Found<PagesGate> {
    const LOOKBACK: usize = 8;

    let helper = ix
        .literal(b"webview: ordered under the window's frame")
        .one("webview under-frame helper")?;
    let mut funcs = Vec::new();
    let mut loads = Vec::new();
    let mut sites = 0;
    for site in ix.call_sites(helper.start) {
        let Some(steps) = ix.function(site).map(|caller| caller.steps()) else {
            continue;
        };
        let Some(call) = steps
            .iter()
            .position(|step| step.at == site && step.op == Op::Call(helper.start))
        else {
            continue;
        };
        sites += 1;
        let window = &steps[call.saturating_sub(LOOKBACK)..call];
        let gate = window.windows(2).rev().find_map(|pair| {
            let Op::Call(target) = pair[0].op else {
                return None;
            };
            let on_false = matches!(
                pair[1].native,
                Native::Arm64(
                    Insn::Tbz {
                        rt: 0,
                        bit: 0,
                        nonzero: false,
                        ..
                    } | Insn::Cbz {
                        rt: 0,
                        nonzero: false,
                        ..
                    }
                )
            );
            (on_false && ix.func(target).is_ok()).then_some(target)
        });
        if let Some(gate) = gate {
            funcs.push(gate);
            continue;
        }
        loads.extend(
            window
                .windows(2)
                .rev()
                .find_map(|pair| lazy_load(ix, pair, site)),
        );
    }
    funcs.sort_unstable();
    funcs.dedup();
    if loads.is_empty() {
        return one("pages_under_frame", &funcs).map(PagesGate::Func);
    }
    let globals = loads
        .iter()
        .map(|&(_, global)| global)
        .collect::<std::collections::BTreeSet<_>>();
    if !funcs.is_empty() || loads.len() != sites || globals.len() != 1 {
        return Err(format!(
            "pages_under_frame: {funcs:x?} and lazy reads {loads:x?} gate {sites} calls"
        ));
    }
    Ok(PagesGate::Loads(
        loads.into_iter().map(|(load, _)| load).collect(),
    ))
}

fn lazy_load(
    ix: &Index<'_>,
    pair: &[crate::index::Step],
    site: usize,
) -> Option<(GateLoad, usize)> {
    const LDRB: u32 = 0x3940_0000;
    let Op::Global {
        target,
        store: false,
    } = pair[0].op
    else {
        return None;
    };
    let word = u32::from_le_bytes(ix.image.read(pair[0].at, 4)?.try_into().ok()?);
    let reg = u8::try_from(word & 0x1F).ok()?;
    let Native::Arm64(Insn::Tbz {
        rt,
        bit: 0,
        nonzero: false,
        target: past,
    }) = pair[1].native
    else {
        return None;
    };
    (word & 0xFFC0_0000 == LDRB && usize::from(rt) == usize::from(reg) && past > site).then_some((
        GateLoad {
            at: pair[0].at,
            reg,
        },
        target,
    ))
}
