//! Dice for the round. The server rolls, so nobody can help their luck. A roll
//! begins with a sign that nobody can type, so it cannot be imitated either.
const MARK: char = '\u{2}';
/// The most dice in one roll.
const DICE: usize = 100;

pub struct Roll<'a> {
    /// What was rolled, like `2w20h1 + 5`.
    pub what: &'a str,
    /// Every single die.
    pub each: &'a str,
    pub total: &'a str,
}
/// Reads a message from the server.
pub fn read(text: &str) -> Option<Roll<'_>> {
    let mut parts = text.strip_prefix(MARK)?.split(MARK);
    Some(Roll {
        what: parts.next()?,
        each: parts.next()?,
        total: parts.next()?,
    })
}
/// The formula behind `/w`, `/r`, `/wurf` or `/roll`, if it is such a message.
fn command(text: &str) -> Option<&str> {
    let rest = text.trim().strip_prefix('/')?;
    let end = rest.find(|c: char| !c.is_ascii_alphabetic());
    let (word, formula) = rest.split_at(end.unwrap_or(rest.len()));
    let known = ["w", "r", "wurf", "roll"].contains(&word.to_ascii_lowercase().as_str());
    // `/w20` means one die with 20 sides.
    let attached =
        word.eq_ignore_ascii_case("w") && formula.starts_with(|c: char| c.is_ascii_digit());
    known.then(|| if attached { &text.trim()[1..] } else { formula })
}
/// From 1 to `sides`, all equally likely.
fn die(sides: u32) -> u32 {
    let fair = u32::MAX - u32::MAX % sides;
    loop {
        let mut raw = [0; 4];
        if getrandom::getrandom(&mut raw).is_err() {
            continue;
        }
        let n = u32::from_ne_bytes(raw);
        if n < fair {
            return n % sides + 1;
        }
    }
}
/// None if the text is no roll at all, an error if it is not understood.
pub fn roll(text: &str) -> Option<Result<String, ()>> {
    command(text).map(|f| throw(f, &mut die).ok_or(()))
}
fn throw(formula: &str, die: &mut dyn FnMut(u32) -> u32) -> Option<String> {
    let mut f: String = formula.chars().filter(|c| !c.is_whitespace()).collect();
    f = f.to_lowercase().replace('d', "w");
    if f.is_empty() {
        f = "1w20".into()
    }
    if f.len() > 60 {
        return None;
    }
    let (mut what, mut each, mut total, mut count) = (String::new(), vec![], 0i64, 0);
    let mut rest = f.as_str();
    let mut sign = 1;
    if let Some(r) = rest.strip_prefix('-') {
        (rest, sign, what) = (r, -1, "-".into());
    }
    loop {
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        let (term, after) = rest.split_at(end);
        if let Some((n, sides)) = term.split_once('w') {
            let n: usize = if n.is_empty() { 1 } else { n.parse().ok()? };
            // Keep the highest or lowest only.
            let at = sides.find(['h', 'l']).unwrap_or(sides.len());
            let (sides, keep) = sides.split_at(at);
            let sides: u32 = if sides == "%" {
                100
            } else {
                sides.parse().ok()?
            };
            count += n;
            if n == 0 || count > DICE || !(2..=1000).contains(&sides) {
                return None;
            }
            let rolled: Vec<u32> = (0..n).map(|_| die(sides)).collect();
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by_key(|i| rolled[*i]);
            let kept = match keep.chars().next() {
                None => n,
                Some(_) if keep.len() == 1 => 1,
                Some(_) => keep[1..].parse().ok().filter(|k| (1..=n).contains(k))?,
            };
            if keep.starts_with('h') {
                order.reverse()
            }
            let counts = &order[..kept];
            let shown: Vec<String> = rolled
                .iter()
                .enumerate()
                .map(|(i, r)| match counts.contains(&i) {
                    true => r.to_string(),
                    false => format!("({r})"),
                })
                .collect();
            each.push(shown.join(", "));
            total += sign * counts.iter().map(|i| rolled[*i] as i64).sum::<i64>();
            what += &format!("{n}w{sides}{keep}");
        } else {
            let n: u32 = term.parse().ok().filter(|n| *n <= 100_000)?;
            total += sign * n as i64;
            what += &n.to_string();
        }
        match after.chars().next() {
            None => break,
            Some(c) => {
                sign = if c == '-' { -1 } else { 1 };
                what += &format!(" {c} ");
                rest = &after[1..];
            }
        }
    }
    // A sum without dice is no roll.
    (count > 0).then(|| format!("{MARK}{what}{MARK}{}{MARK}{total}", each.join(" | ")))
}
#[test]
fn formulas_are_understood() {
    let mut next = 0;
    let mut fixed = |sides: u32| {
        next = next % sides.min(6) + 1;
        next
    };
    let mut check = |f: &str| {
        throw(f, &mut fixed).map(|t| {
            let r = read(&t).unwrap();
            format!("{} = {} = {}", r.what, r.each, r.total)
        })
    };
    assert_eq!(check("2W6 + 3").unwrap(), "2w6 + 3 = 1, 2 = 6");
    assert_eq!(check("2d20h1-1").unwrap(), "2w20h1 - 1 = (3), 4 = 3");
    assert_eq!(check("2w20l").unwrap(), "2w20l = 5, (6) = 5");
    assert_eq!(check("").unwrap(), "1w20 = 1 = 1");
    for bad in [
        "w",
        "0w6",
        "101w6",
        "60w6+60w6",
        "2w1",
        "2w6h3",
        "5",
        "2w6+",
        "x",
        "1w6*2",
        "w6hä",
    ] {
        assert!(check(bad).is_none(), "{bad}");
    }
    assert_eq!(command("/w20"), Some("w20"));
    assert_eq!(command("/roll 3d6"), Some(" 3d6"));
    assert_eq!(command("/W"), Some(""));
    assert!(command("/wetter").is_none() && command("w20").is_none());
}
#[test]
fn dice_are_fair() {
    let mut seen = [0; 6];
    for _ in 0..60_000 {
        seen[die(6) as usize - 1] += 1;
    }
    assert!(seen.iter().all(|n| (9_400..10_600).contains(n)), "{seen:?}");
}
