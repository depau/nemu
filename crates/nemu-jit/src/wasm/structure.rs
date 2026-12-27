//! Turns blocks with any edges between them into wasm's nested blocks and loops.
//!
//! The method is that of Norman Ramsey's "Beyond Relooper": code is placed along the tree of
//! dominators, a block that several forward edges lead to stands behind a wasm block, and one
//! that a backward edge leads to begins a wasm loop. What a loop leaves to stands behind it.
//!
//! That needs loops with one entry. [`single_entries`] gives one to those that have more, and
//! leaves all others alone.

/// Up to two blocks that a block goes on to. If it is one, that is the first.
pub type Next = [Option<u32>; 2];

/// What a function consists of, from its first byte to its last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Token {
    Block,
    Loop,
    /// The code of a block without its jump, but with its condition if it has two ways on, and
    /// with its return if it has none.
    Code(u32),
    /// Runs if the condition is 0 when `not`.
    If { not: bool },
    End,
    Br(u32),
    BrIf { not: bool, depth: u32 },
}

pub struct Structure {
    pub tokens: Vec<Token>,
    /// The blocks in the order of their code: each comes behind all that dominate it.
    pub order: Vec<u32>,
    /// For each block, its place in `order`, or [`NONE`] if nothing leads to it.
    pub place: Vec<u32>,
    /// For each place, the innermost loop.
    loop_at: Vec<u32>,
    /// The loop around each, its first place, and its last.
    loops: Vec<(u32, u32, u32)>,
}

pub const NONE: u32 = u32::MAX;

impl Structure {
    /// The last place where a value must be kept that is made at one place and used at
    /// another: a loop that does not make it again needs it in all rounds.
    pub fn needed_until(&self, made: u32, used: u32) -> u32 {
        let (mut l, mut until) = (self.loop_at[used as usize], used);
        while l != NONE {
            let (around, first, last) = self.loops[l as usize];
            if (first..=last).contains(&made) {
                break;
            }
            (l, until) = (around, last);
        }
        until
    }
}

/// Blocks in an order in which each comes before those it leads to, but for backward edges.
struct Graph {
    order: Vec<u32>,
    place: Vec<u32>,
    /// By place: the immediate dominator, and the places that lead there.
    dominator: Vec<u32>,
    before: Vec<Vec<u32>>,
}

impl Graph {
    /// Block 0 is the first.
    fn new(next: &[Next], cold: &[bool]) -> Self {
        const OPEN: u32 = NONE - 1;
        let mut place = vec![NONE; next.len()];
        let mut order = Vec::with_capacity(next.len());
        let mut open = vec![(0u32, 0)];
        place[0] = OPEN;
        while let Some((block, n)) = open.last_mut() {
            // the first to be left comes last, so cold ones are entered first
            let [a, b] = next[*block as usize];
            let swap = b.is_some_and(|b| cold[b as usize]);
            let way = if (*n == 0) == swap { b } else { a };
            if *n == 2 {
                order.push(*block);
                open.pop();
                continue;
            }
            *n += 1;
            if let Some(to) = way.filter(|&to| place[to as usize] == NONE) {
                place[to as usize] = OPEN;
                open.push((to, 0));
            }
        }
        order.reverse();
        for (i, &block) in order.iter().enumerate() {
            place[block as usize] = i as u32;
        }
        let mut before = vec![Vec::new(); order.len()];
        for (i, &block) in order.iter().enumerate() {
            for to in next[block as usize].into_iter().flatten() {
                before[place[to as usize] as usize].push(i as u32);
            }
        }
        // Cooper, Harvey and Kennedy
        let mut dominator = vec![NONE; order.len()];
        dominator[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for i in 1..order.len() {
                let known = before[i].iter().copied().filter(|&b| dominator[b as usize] != NONE);
                let new = known.reduce(|mut a, mut b| {
                    while a != b {
                        if a > b { a = dominator[a as usize] } else { b = dominator[b as usize] }
                    }
                    a
                });
                let new = new.expect("the order begins at the first block");
                changed |= std::mem::replace(&mut dominator[i], new) != new;
            }
        }
        Graph { order, place, dominator, before }
    }

    fn dominates(&self, a: u32, mut b: u32) -> bool {
        while b > a {
            b = self.dominator[b as usize];
        }
        a == b
    }

    /// Has every loop one entry?
    fn is_reducible(&self) -> bool {
        self.before.iter().zip(0..).all(|(before, i)| before.iter().all(|&b| b < i || self.dominates(i, b)))
    }
}

/// Changes needed to give each loop a single entry.
pub trait Blocks {
    fn next(&self) -> &[Next];
    /// A new block that notes `n` and goes on to `to`.
    fn note(&mut self, n: u32, to: u32) -> u32;
    /// A new block, that goes to one of `targets` by the number noted last.
    fn select(&mut self, targets: &[u32]) -> u32;
    /// Let `from` go to `new` where it went to `old`.
    fn redirect(&mut self, from: u32, old: u32, new: u32);
}

/// Put a new block before each loop that has several entries. It gets all jumps to them and
/// passes them on, so that it is the only entry. Loops inside stay as they are.
pub fn single_entries(blocks: &mut impl Blocks, cold: &[bool]) {
    let graph = Graph::new(blocks.next(), cold);
    if graph.is_reducible() {
        return;
    }
    let mut regions = vec![graph.order];
    while let Some(region) = regions.pop() {
        for mut knot in knots(blocks.next(), &region) {
            let mut inside = vec![false; blocks.next().len()];
            knot.iter().for_each(|&b| inside[b as usize] = true);
            let reached = |from: usize| graph.place.get(from).is_none_or(|&p| p != NONE);
            let outside = blocks.next().iter().enumerate().filter(|(from, _)| !inside[*from] && reached(*from));
            let mut entries: Vec<u32> = outside.flat_map(|(_, next)| next.iter().flatten().copied()).filter(|&to| inside[to as usize]).collect();
            entries.sort_unstable();
            entries.dedup();
            let [entry] = entries[..] else {
                let count = blocks.next().len();
                let head = blocks.select(&entries);
                knot.extend(head + 1..blocks.next().len() as u32); // what else it is made of
                for (n, &entry) in entries.iter().enumerate() {
                    // apart, since only one of them is in the loop
                    let (outer, inner) = (blocks.note(n as u32, head), blocks.note(n as u32, head));
                    for from in 0..count {
                        blocks.redirect(from as u32, entry, if inside[from] { inner } else { outer });
                    }
                    knot.push(inner);
                }
                regions.push(knot);
                continue;
            };
            knot.retain(|&b| b != entry);
            regions.push(knot);
        }
    }
}

/// The largest sets of blocks in `region` where each leads to each other (Tarjan). Single blocks
/// are none.
fn knots(next: &[Next], region: &[u32]) -> Vec<Vec<u32>> {
    const NEW: u32 = NONE - 1;
    // NONE: not in the region, or done
    let mut number = vec![NONE; next.len()];
    region.iter().for_each(|&b| number[b as usize] = NEW);
    let mut low = vec![0; next.len()];
    let (mut stack, mut found, mut count) = (Vec::new(), Vec::new(), 0);
    for &root in region {
        if number[root as usize] != NEW {
            continue;
        }
        let mut open = vec![(root, 0)];
        while let Some((block, n)) = open.last_mut() {
            let b = *block as usize;
            if *n == 0 {
                (number[b], low[b]) = (count, count);
                count += 1;
                stack.push(*block);
            }
            if let Some(&way) = next[b].get(*n) {
                *n += 1;
                match way.map(|to| (to, number[to as usize])) {
                    Some((to, NEW)) => open.push((to, 0)),
                    Some((_, n)) if n != NONE => low[b] = low[b].min(n),
                    _ => {}
                }
                continue;
            }
            open.pop();
            if let Some((parent, _)) = open.last() {
                low[*parent as usize] = low[*parent as usize].min(low[b]);
            }
            if low[b] == number[b] {
                let from = stack.iter().rposition(|&s| s as usize == b).expect("it is on the stack");
                let knot = stack.split_off(from);
                knot.iter().for_each(|&k| number[k as usize] = NONE);
                if knot.len() > 1 {
                    found.push(knot);
                }
            }
        }
    }
    found
}

/// Place the blocks. All loops must have a single entry.
pub fn structure(next: &[Next], cold: &[bool]) -> Structure {
    let Graph { order, place, dominator, before } = Graph::new(next, cold);
    let count = order.len();
    let is_cold = |i: u32| cold[order[i as usize] as usize];

    // the blocks of each loop, inner loops first, as those begin later
    let mut loop_of = vec![NONE; count];
    let mut loops: Vec<(u32, u32)> = Vec::new(); // the loop around, and the entry
    for head in (0..count as u32).rev() {
        let mut work: Vec<u32> = before[head as usize].iter().copied().filter(|&b| b >= head).collect();
        if work.is_empty() {
            continue;
        }
        let new = loops.len() as u32;
        loops.push((NONE, head));
        while let Some(mut at) = work.pop() {
            // the outermost loop around it that is known
            let mut l = loop_of[at as usize];
            while l != NONE && loops[l as usize].0 != NONE {
                l = loops[l as usize].0;
            }
            if l == new {
                continue;
            }
            if l == NONE {
                loop_of[at as usize] = new;
            } else {
                loops[l as usize].0 = new;
                at = loops[l as usize].1;
            }
            if at != head {
                work.extend(&before[at as usize]);
            }
        }
        debug_assert!(loop_of[head as usize] != NONE);
    }
    let in_loop = |at: u32, l: u32| {
        let mut around = loop_of[at as usize];
        while around != NONE && around != l {
            around = loops[around as usize].0;
        }
        around == l
    };

    // where each stands: inside the wasm loop or block that begins at its dominator, or behind
    // the outermost loop that it is not in but its dominator is
    let mut inner: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut behind: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut is_inline = vec![false; count];
    for i in (1..count as u32).rev() {
        let parent = dominator[i as usize];
        let (mut l, mut left) = (loop_of[parent as usize], NONE);
        while l != NONE && !in_loop(i, l) {
            (l, left) = (loops[l as usize].0, l);
        }
        if left != NONE {
            behind[loops[left as usize].1 as usize].push(i);
        } else if before[i as usize].iter().filter(|&&b| b < i).count() > 1 {
            inner[parent as usize].push(i);
        } else {
            is_inline[i as usize] = true;
        }
    }

    enum Step {
        Tree(u32),
        EndBlock,
        /// Of a loop or a condition.
        End,
    }
    let mut tokens = Vec::with_capacity(4 * count);
    let mut placed = Vec::with_capacity(count);
    let mut steps = vec![Step::Tree(0)];
    let mut depth = 0u32;
    // for each block, how many constructs were open when the one began that a jump to it names
    let mut label = vec![0u32; count];
    while let Some(step) = steps.pop() {
        let i = match step {
            Step::Tree(i) => i as usize,
            end => {
                // a jump to the end of a block that ends here
                if matches!(end, Step::EndBlock) && tokens.last() == Some(&Token::Br(0)) {
                    tokens.pop();
                }
                tokens.push(Token::End);
                depth -= 1;
                continue;
            }
        };
        let mut open = |later: &[u32], steps: &mut Vec<Step>, tokens: &mut Vec<Token>, depth: &mut u32| {
            for &l in later {
                tokens.push(Token::Block);
                steps.extend([Step::Tree(l), Step::EndBlock]);
                *depth += 1;
                label[l as usize] = *depth;
            }
        };
        open(&behind[i], &mut steps, &mut tokens, &mut depth);
        let loops_here = loop_of[i] != NONE && loops[loop_of[i] as usize].1 == i as u32;
        if loops_here {
            tokens.push(Token::Loop);
            steps.push(Step::End);
            depth += 1;
        }
        let round = depth;
        open(&inner[i], &mut steps, &mut tokens, &mut depth);
        if loops_here {
            label[i] = round;
        }
        tokens.push(Token::Code(order[i]));
        placed.push(order[i]);
        let ways = next[order[i] as usize].map(|n| n.map(|b| place[b as usize]));
        // a backward edge goes to a loop, whatever leads there from before
        let inline = |to: u32| is_inline[to as usize] && to as usize > i;
        let jump = |to: u32| depth - label[to as usize];
        match ways {
            [None, _] => {}
            [Some(to), None] if inline(to) => steps.push(Step::Tree(to)),
            [Some(to), None] => tokens.push(Token::Br(jump(to))),
            [Some(yes), Some(no)] => match (inline(yes), inline(no)) {
                (false, false) => tokens.extend([Token::BrIf { not: false, depth: jump(yes) }, Token::Br(jump(no))]),
                (false, true) => {
                    tokens.push(Token::BrIf { not: false, depth: jump(yes) });
                    steps.push(Step::Tree(no));
                }
                (true, false) => {
                    tokens.push(Token::BrIf { not: true, depth: jump(no) });
                    steps.push(Step::Tree(yes));
                }
                (true, true) => {
                    let not = is_cold(no) && !is_cold(yes);
                    let (first, second) = if not { (no, yes) } else { (yes, no) };
                    tokens.push(Token::If { not });
                    depth += 1;
                    steps.extend([Step::Tree(second), Step::End, Step::Tree(first)]);
                }
            },
        }
    }

    let mut at = vec![NONE; next.len()];
    for (n, &block) in placed.iter().enumerate() {
        at[block as usize] = n as u32;
    }
    let loop_at: Vec<u32> = placed.iter().map(|&b| loop_of[place[b as usize] as usize]).collect();
    let mut ranges: Vec<_> = loops.iter().map(|&(around, head)| (around, at[order[head as usize] as usize], 0)).collect();
    for (n, &l) in loop_at.iter().enumerate() {
        let mut l = l;
        while l != NONE {
            ranges[l as usize].2 = n as u32;
            l = ranges[l as usize].0;
        }
    }
    Structure { tokens, order: placed, place: at, loop_at, loops: ranges }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain {
        next: Vec<Next>,
        /// What the new blocks do, by number.
        notes: Vec<(u32, u32)>,
        selects: Vec<(u32, u32)>,
    }

    impl Blocks for Plain {
        fn next(&self) -> &[Next] {
            &self.next
        }
        fn note(&mut self, n: u32, to: u32) -> u32 {
            self.next.push([Some(to), None]);
            self.notes.push((self.next.len() as u32 - 1, n));
            self.next.len() as u32 - 1
        }
        fn select(&mut self, targets: &[u32]) -> u32 {
            let first = self.next.len() as u32;
            for (n, &to) in targets[1..].iter().enumerate() {
                let n = n as u32;
                let other = if n as usize + 2 == targets.len() { targets[0] } else { first + n + 1 };
                self.next.push([Some(to), Some(other)]);
                self.selects.push((first + n, n + 1));
            }
            first
        }
        fn redirect(&mut self, from: u32, old: u32, new: u32) {
            self.next[from as usize].iter_mut().filter(|n| **n == Some(old)).for_each(|n| *n = Some(new));
        }
    }

    fn random(x: &mut u32, below: usize) -> usize {
        *x = x.wrapping_mul(0x9E37_79B1).wrapping_add(0x7F4A_7C15);
        (*x >> 8) as usize % below
    }

    /// Where the construct ends that is `depth` levels around what is before token `at`.
    fn end(tokens: &[Token], at: usize, depth: u32) -> usize {
        let mut open = depth as i32 + 1;
        (at..tokens.len()).find(|&i| {
            match tokens[i] {
                Token::End => open -= 1,
                Token::Block | Token::Loop | Token::If { .. } => open += 1,
                _ => {}
            }
            open == 0
        }).unwrap()
    }

    fn begin(tokens: &[Token], end: usize) -> usize {
        (0..end).rev().find(|&i| matches!(tokens[i], Token::Block | Token::Loop | Token::If { .. }) && self::end(tokens, i + 1, 0) == end).unwrap()
    }

    /// Any graph: a walk through the tokens visits the blocks that a walk through the graph does.
    #[test]
    fn random_graphs() {
        let (mut x, mut knotted) = (1u32, 0);
        for _ in 0..3_000 {
            let x = &mut x;
            let count = 2 + random(x, 14);
            let mut next: Vec<Next> = Vec::new();
            for _ in 0..count {
                let mut to = || Some(1 + random(x, count - 1) as u32);
                let (a, b) = (to(), to());
                next.push(match random(x, 8) {
                    0 => [None, None],
                    1..=3 => [a, None],
                    _ if a == b => [a, None],
                    _ => [a, b],
                });
            }
            let mut cold: Vec<bool> = (0..count).map(|_| random(x, 4) == 0).collect();
            let mut plain = Plain { next: next.clone(), notes: vec![], selects: vec![] };
            single_entries(&mut plain, &cold);
            knotted += u32::from(!plain.notes.is_empty());
            cold.resize(plain.next.len(), false);
            assert!(Graph::new(&plain.next, &cold).is_reducible(), "{next:?}");
            let s = structure(&plain.next, &cold);
            for _ in 0..4 {
                let (mut expected, mut at, mut noted, mut way, mut left) = (0u32, 0, 0, false, 40);
                while left > 0 {
                    let token = s.tokens[at];
                    at += 1;
                    let depth = match token {
                        Token::Code(b) => {
                            if let Some(note) = plain.notes.iter().find(|n| n.0 == b) {
                                noted = note.1;
                            } else if let Some(select) = plain.selects.iter().find(|s| s.0 == b) {
                                way = select.1 == noted;
                            } else {
                                assert_eq!(b, expected, "{next:?}");
                                left -= 1;
                                let [Some(yes), no] = next[b as usize] else { break };
                                way = random(x, 2) == 0;
                                expected = no.filter(|_| !way).unwrap_or(yes);
                            }
                            continue;
                        }
                        Token::Br(depth) => depth,
                        Token::BrIf { not, depth } if way != not => depth,
                        Token::If { not } if way == not => {
                            at = end(&s.tokens, at, 0) + 1;
                            continue;
                        }
                        _ => continue,
                    };
                    let end = end(&s.tokens, at, depth);
                    let begin = begin(&s.tokens, end);
                    at = if s.tokens[begin] == Token::Loop { begin + 1 } else { end + 1 };
                }
            }
        }
        assert!(knotted > 300, "{knotted}");
    }
}
