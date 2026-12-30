//! What is mirrored is traced for every pixel, and each frame with other rays.
//!
//! For the reflections as Ray Reconstruction wants them: every ray as it came,
//! none of them smoothed. The host asks for this row by its name where it gives
//! the title's own filters up; elsewhere it is off.
//!
//! - The three programs that choose the rays (solid things, water, water that
//!   also looks in the picture) take the two numbers a ray is made from out of a
//!   table of 128 by 128, moved a little each frame. The model sees the table's
//!   pattern. Now they are hashed from the pixel, the try and the frame; the
//!   program of solid things also moves its place in the table with every turn of
//!   the frames, for what else it takes from there.
//! - The same three spread the rays of a rough surface less than it is rough, to have
//!   less noise: the title's filters behind them make up for what is not blurred. With
//!   those given up a rough floor mirrors like a smooth one. Now they are spread in
//!   full. (This is not in Tequila.)
//! - The program that thins the rays out, where the picture of before did not
//!   change or a surface is rough, traces them all. What it writes to say how a
//!   ray was sorted stays.
//! The program that writes the surfaces of a tile stays as it is. Where a surface
//! gets too rough for a ray it leaves rays out by a pattern that moves with each
//! frame. Beer has it leave out none but there where all are: in this picture that
//! is a hard, frayed edge between what mirrors and what does not.
//!
//! From Tequila (`larp-shader/src/emit/lower/rr_raw.rs`), there after
//! larp-more-better v0.8.1 (Beer); all of them GPL-3.0-or-later. There it is done
//! to the console's instructions, here to the clean program: a line is known by
//! the instruction it stands for and by what it does.

use enginehook_decompiler::clean::{
    Access, Address, Clean, Compare, Def, Input, Offset, Op, Scalar, Stmt, Ty, Value, What,
};
use enginehook_decompiler::edit::{self, Edit};

/// The byte of the frame's constants with the size of the picture's turn.
const TURN: u32 = 0x308;
/// The byte with how much narrower than the surface is rough its rays are spread.
const NARROW: u32 = 0x1F0;

/// Where one of the programs that choose rays has what is needed, each by the
/// console instruction.
struct Rays {
    /// The remainder that takes the frame's number.
    frame: u32,
    /// A read of the frame's constants.
    constants: u32,
    /// The read of the table, and the two bytes taken of its word.
    table: u32,
    bytes: [u32; 2],
    solid: bool,
}

const RAYS: [Rays; 3] = [
    Rays { frame: 0x19DC, constants: 0x1960, table: 0x1AAC, bytes: [0x1ABC, 0x1AB8], solid: true },
    Rays { frame: 0x654, constants: 0x5C8, table: 0x6DC, bytes: [0x6E8, 0x6EC], solid: false },
    Rays { frame: 0x7B0, constants: 0x74C, table: 0x80C, bytes: [0x818, 0x81C], solid: false },
];
/// Of the program of solid things: the read at the pixel's own place, the number
/// of the try, and the place in the table.
const PIXEL: u32 = 0x328;
const TRY: u32 = 0x1A90;
const PLACE: u32 = 0x1930;

/// The question whether a ray is thinned out, and the first one, which knows what
/// the program runs for.
const THIN: u32 = 0xA4C;
const KIND: u32 = 0x38;
/// The kinds it runs for: solid things, water, glass.
const KINDS: u32 = 3;

fn at(p: &Clean, place: u32, is: impl Fn(&Def) -> bool) -> Option<Def> {
    let mut found = p.values.iter().filter(|d| d.place == place && is(d));
    let first = found.next()?;
    found.all(|d| d.args == first.args && d.op == first.op).then_some(*first)
}

fn access(p: &Clean, place: u32) -> Option<Access> {
    let read = |d: &Def| matches!(d.op, Op::Access(a) if matches!(p.access(a).what, What::Load { .. }));
    let Op::Access(id) = at(p, place, read)?.op else { return None };
    Some(*p.access(id))
}

struct Seed {
    frame: Value,
    x: Value,
    y: Value,
    try_: Option<Value>,
    constants: Access,
}

/// What a ray's numbers are hashed from, found before anything is changed.
fn seed(p: &mut Clean, r: &Rays) -> Option<Seed> {
    let frame = at(p, r.frame, |d| d.op == Op::UnsignedMulHigh)?.args[0];
    let constants = access(p, r.constants)?;
    if !matches!(constants.at, Address::Bytes(Offset { value: None, .. })) {
        return None;
    }
    let (x, y, try_);
    if r.solid {
        let Address::Texel([Some(column), Some(row), None, None]) = access(p, PIXEL)?.at else { return None };
        (x, y) = (column, row);
        try_ = Some(at(p, TRY, |d| d.op == Op::IntSub)?.args[1]);
    } else {
        // The word of the table and where it was read: another pair for each ray.
        let Address::Texel([Some(index), None, None, None]) = access(p, r.table)?.at else { return None };
        (x, y) = (index, index);
        try_ = None;
    }
    Some(Seed { frame, x, y, try_, constants })
}

fn input(p: &mut Clean, input: Input) -> Value {
    if let Some(n) = p.values.iter().position(|d| d.op == Op::Input(input)) {
        return Value(n as u32);
    }
    p.add(Def {
        op: Op::Input(input),
        ty: Ty::U32,
        args: [Value::NONE; 4],
        uniform: matches!(input, Input::GroupId(_)),
        precise: false,
        place: u32::MAX,
    })
}

/// Three numbers mixed into three (`pcg3d16` of Jarzynski and Olano); the one asked
/// for, as the table's byte would have been: from -0.5 to 255.5.
fn hashed(e: &mut Edit, from: [Value; 3], channel: usize, for_: Value) -> [Value; 2] {
    let k = |e: &mut Edit, bits: u32| e.constant(Scalar::U32, bits);
    let [mul, add, sixteen, eight] = [1_664_525, 1_013_904_223, 16, 8].map(|bits| k(e, bits));
    let mut v = from.map(|a| {
        let a = e.make(Op::IntMul, Ty::U32, &[a, mul], for_);
        e.make(Op::IntAdd, Ty::U32, &[a, add], for_)
    });
    for round in 0..2 {
        for (i, j, k) in [(0, 1, 2), (1, 2, 0), (2, 0, 1)] {
            let product = e.make(Op::IntMul, Ty::U32, &[v[j], v[k]], for_);
            v[i] = e.make(Op::IntAdd, Ty::U32, &[v[i], product], for_);
        }
        if round == 0 {
            v = v.map(|a| {
                let high = e.make(Op::ShiftRight, Ty::U32, &[a, sixteen], for_);
                e.make(Op::Xor, Ty::U32, &[a, high], for_)
            });
        }
    }
    let bits = e.make(Op::ShiftRight, Ty::U32, &[v[channel], eight], for_);
    let number = e.make(Op::UnsignedToFloat, Ty::F32, &[bits], for_);
    let scale = e.constant(Scalar::F32, (256.0f32 / 16_777_216.0).to_bits());
    let half = e.constant(Scalar::F32, (-0.5f32).to_bits());
    [e.make(Op::FloatMul, Ty::F32, &[number, scale], for_), half]
}

/// The numbers of a ray are hashed.
fn rays(p: &mut Clean, r: &Rays) -> bool {
    let Some(seed) = seed(p, r) else { return false };
    let own = (!r.solid).then(|| [Input::GroupId(0), Input::GroupIndex].map(|i| input(p, i)));
    let mut seen = [0; 3];
    let mut narrow = 0;
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let d = *e.p.def(v);
        if let Op::Access(id) = d.op {
            let a = *e.p.access(id);
            let own = a.on == seed.constants.on && a.at == Address::Bytes(Offset { value: None, fixed: NARROW });
            if !own || d.ty != Ty::F32 {
                return false;
            }
            narrow += 1;
            let read = e.effect(d);
            let none = e.constant(Scalar::F32, 0);
            let not = e.def(Op::FloatMul, Ty::F32, &[read, none], v);
            e.p.values[v.0 as usize] = not;
            return true;
        }
        let channel = r.bytes.iter().enumerate().find(|&(n, &place)| d.place == place && d.op == Op::ByteToFloat(n as u8));
        if let Some((channel, _)) = channel {
            seen[channel] += 1;
            let k = |e: &mut Edit, bits: u32| e.constant(Scalar::U32, bits);
            let [golden, eight, sixteen] = [0x9E37_79B9, 8, 16].map(|bits| k(e, bits));
            let (x, y) = if let Some([group, thread]) = own {
                let word = e.make(Op::IntMul, Ty::U32, &[d.args[0], golden], v);
                let x = e.make(Op::IntAdd, Ty::U32, &[word, seed.x], v);
                let group = e.make(Op::ShiftLeft, Ty::U32, &[group, eight], v);
                (x, e.make(Op::IntAdd, Ty::U32, &[group, thread], v))
            } else {
                let turn = e.make(Op::ShiftLeft, Ty::U32, &[seed.try_.unwrap_or(sixteen), sixteen], v);
                (e.make(Op::Xor, Ty::U32, &[seed.x, turn], v), seed.y)
            };
            e.p.accesses.push(Access {
                at: Address::Bytes(Offset { value: None, fixed: TURN }),
                what: What::Load { mask: 1, level: None },
                field: None,
                ..seed.constants
            });
            let id = enginehook_decompiler::clean::AccessId(e.p.accesses.len() as u32 - 1);
            let turn = e.effect(Def { op: Op::Access(id), ty: Ty::U32, args: [Value::NONE; 4], uniform: true, precise: false, place: d.place });
            let frame = e.make(Op::ShiftLeft, Ty::U32, &[seed.frame, sixteen], v);
            let z = e.make(Op::Xor, Ty::U32, &[turn, frame], v);
            let [a, b] = hashed(e, [x, y, z], channel, v);
            let sum = e.def(Op::FloatAdd, Ty::F32, &[a, b], v);
            e.p.values[v.0 as usize] = sum;
            return true;
        }
        if r.solid && d.place == PLACE && d.op == Op::Or {
            seen[2] += 1;
            // The place: seven bits across and seven down, each moved by its own
            // step with every eighth frame.
            let [three, seven, mask, across, down] = [3, 7, 127, 37, 89].map(|bits| e.constant(Scalar::U32, bits));
            let old = e.make(d.op, d.ty, &d.args[..2], v);
            let turn = e.make(Op::ShiftRight, Ty::U32, &[seed.frame, three], v);
            let turn = e.make(Op::And, Ty::U32, &[turn, seven], v);
            let [by_x, by_y] = [across, down].map(|step| e.make(Op::IntMul, Ty::U32, &[turn, step], v));
            let x = e.make(Op::IntAdd, Ty::U32, &[old, by_x], v);
            let x = e.make(Op::And, Ty::U32, &[x, mask], v);
            let y = e.make(Op::ShiftRight, Ty::U32, &[old, seven], v);
            let y = e.make(Op::IntAdd, Ty::U32, &[y, by_y], v);
            let y = e.make(Op::And, Ty::U32, &[y, mask], v);
            let y = e.make(Op::ShiftLeft, Ty::U32, &[y, seven], v);
            let both = e.def(Op::Or, d.ty, &[y, x], v);
            e.p.values[v.0 as usize] = both;
            return true;
        }
        false
    });
    narrow > 0 && seen[0] > 0 && seen[1] > 0 && (seen[2] > 0) == r.solid
}

/// Every ray is traced.
fn all_traced(p: &mut Clean) -> bool {
    // The program's first question: whether the kind is 0.
    let Some(first) = at(p, KIND, |d| d.op == Op::Compare(Compare::IntEq)) else { return false };
    let [a, b] = [first.args[0], first.args[1]];
    let kind = if p.constant(a) == Some(0) { b } else { a };
    let mut seen = 0;
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let d = *e.p.def(v);
        if d.place != THIN || d.op != Op::Compare(Compare::IntNe) {
            return false;
        }
        seen += 1;
        let most = e.constant(Scalar::U32, KINDS);
        let old = e.make(d.op, d.ty, &d.args[..2], v);
        let known = e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[kind, most], v);
        let either = e.def(Op::BoolOr, Ty::BOOL, &[old, known], v);
        e.p.values[v.0 as usize] = either;
        true
    });
    seen > 0
}

/// A program has the form of one of them, and is changed only as a whole.
pub(crate) fn every(p: &mut Clean) -> bool {
    let changes: [&dyn Fn(&mut Clean) -> bool; 4] =
        [&|p| rays(p, &RAYS[0]), &|p| rays(p, &RAYS[1]), &|p| rays(p, &RAYS[2]), &all_traced];
    let whole = p.clone();
    for change in changes {
        if change(p) {
            return true;
        }
        p.clone_from(&whole);
    }
    false
}
