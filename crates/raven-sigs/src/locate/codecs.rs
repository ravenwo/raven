use std::collections::HashSet;

use crate::{
    Found,
    index::{Index, Op},
    locate::serde_layout,
};

const FIELDS: [&[u8]; 7] = [
    b"name",
    b"type",
    b"priority",
    b"payload_type",
    b"rtx_payload_type",
    b"encode",
    b"decode",
];

const MOST_HOPS: usize = 4;

const HEAD_STEPS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CodecList {
    pub serialize: usize,
    pub size: usize,
    pub name: usize,
    pub kind: usize,
    pub priority: usize,
    pub encode: usize,
    pub decode: usize,
}

pub fn codec_list(ix: &Index<'_>) -> Found<CodecList> {
    let codec = serde_layout::struct_serializer(ix, b"Codec", &FIELDS)?;
    let steps = codec.flat_steps();
    let at = |name: &[u8]| serde_layout::offset(ix, &steps, name);
    let fields = [
        (at(b"name")?, 24),
        (at(b"type")?, 24),
        (at(b"priority")?, 4),
        (at(b"payload_type")?, 1),
        (at(b"rtx_payload_type")?, 2),
        (at(b"encode")?, 1),
        (at(b"decode")?, 1),
    ];
    let mut spans = fields.to_vec();
    spans.sort_unstable();
    if spans
        .windows(2)
        .any(|pair| pair[0].0 + pair[0].1 > pair[1].0)
        || fields[..2].iter().any(|&(offset, _)| offset % 8 != 0)
        || fields[2].0 % 4 != 0
    {
        return Err(format!(
            "Codec fields overlap or are misaligned: {fields:x?}"
        ));
    }
    let size = spans
        .iter()
        .map(|&(offset, len)| offset + len)
        .max()
        .unwrap_or_default()
        .next_multiple_of(8);
    let serialize = list_serializer(ix, codec.start, size)?;
    Ok(CodecList {
        serialize,
        size,
        name: fields[0].0,
        kind: fields[1].0,
        priority: fields[2].0,
        encode: fields[5].0,
        decode: fields[6].0,
    })
}

fn list_serializer(ix: &Index<'_>, codec: usize, size: usize) -> Found<usize> {
    let mut seen = HashSet::from([codec]);
    let mut level = vec![codec];
    for _ in 0..MOST_HOPS {
        level = level
            .iter()
            .flat_map(|&func| callers(ix, func))
            .filter(|&caller| seen.insert(caller))
            .collect();
        let found = level
            .iter()
            .copied()
            .filter(|&func| reads_vec(ix, func, size))
            .collect::<Vec<_>>();
        if !found.is_empty() {
            return crate::one("codec list serializer", &found);
        }
    }
    Err(format!(
        "no caller of Codec's serializer {codec:#x} steps through a Vec by {size:#x}"
    ))
}

fn callers(ix: &Index<'_>, func: usize) -> Vec<usize> {
    let direct = ix
        .call_sites(func)
        .into_iter()
        .filter_map(|site| ix.function(site));
    let through = ix
        .image
        .pointers_to(func)
        .into_iter()
        .flat_map(|slot| ix.loaders(slot..slot + 1));
    direct.chain(through).map(|caller| caller.start).collect()
}

fn reads_vec(ix: &Index<'_>, func: usize, size: usize) -> bool {
    let (Some(arg), Ok(func), Ok(size)) =
        (ix.isa.slot_arg(0), ix.func(func), isize::try_from(size))
    else {
        return false;
    };
    let steps = func.flat_steps();
    let head = &steps[..steps.len().min(HEAD_STEPS)];
    let loads = |offset: isize| {
        head.iter().any(|step| match step.op {
            Op::Load {
                base, offset: at, ..
            } => base == arg && at == offset,
            Op::LoadPair {
                base, offset: at, ..
            } => base == arg && (at == offset || at + 8 == offset),
            _ => false,
        })
    };
    loads(8)
        && loads(16)
        && steps.iter().any(|step| {
            matches!(step.op, Op::Offset { reg, base, offset } if reg == base && offset == size)
                || step.writeback.is_some_and(|(_, by)| by == size)
        })
}
