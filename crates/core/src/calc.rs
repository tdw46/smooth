//! The calculator inside search: `2*(3+4)`, `sqrt(2)`, `15% of 80`.

/// `comma`: the user writes decimals with one, so `1,500` is one and a half. Everybody else means fifteen hundred.
pub fn eval(src: &str, comma: bool) -> Option<f64> {
    parse(src, comma, false).ok().map(|a| a.value)
}

#[derive(Debug, PartialEq)]
pub struct Answer {
    pub value: f64,
    pub repeat: String,
}

pub fn calculate(src: &str, comma: bool) -> Result<Answer, &'static str> {
    parse(src, comma, true)
}

fn parse(src: &str, comma: bool, explicit: bool) -> Result<Answer, &'static str> {
    let s = src.trim().trim_end_matches('=').trim().replace('−', "-").replace('π', "pi");
    let s = s.as_str();
    let s = if comma { s.to_string() } else { ungroup(s) };
    let s = s.replace(',', ".").replace('×', "*").replace('÷', "/").replace(" of ", "*").replace(" z ", "*");
    if !explicit && !s.chars().any(|c| c.is_ascii_digit()) && !s.contains("pi") {
        return Err("Enter a calculation");
    }
    let whole: String = s.split_whitespace().collect();
    // A bare number is not a calculation.
    if (!explicit && whole.parse::<f64>().is_ok()) || !spaced(&s) {
        return Err("Check the expression");
    }
    let mut p = P { c: whole.chars().collect(), i: 0, depth: 0, repeat: None, zero: false };
    let value = p.sum().filter(|_| p.i == p.c.len()).ok_or("Check the expression")?;
    if p.zero {
        return Err("Cannot divide by zero");
    }
    if !value.is_finite() {
        return Err("No finite real result");
    }
    let repeat = p
        .repeat
        .map(|(start, implicit)| {
            let mut tail = String::from(if implicit { "*" } else { "" });
            tail.extend(&p.c[start..]);
            tail
        })
        .unwrap_or_default();
    Ok(Answer { value, repeat })
}

/// `5,000` → `5000`. What is not grouped in thousands stays as it is: `1,5`, `0,500`.
fn ungroup(s: &str) -> String {
    let number = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.');
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(number) {
        let (before, from) = rest.split_at(at);
        let (n, after) = from.split_at(from.find(|c| !number(c)).unwrap_or(from.len()));
        let whole = n.split('.').next().unwrap_or("");
        let groups: Vec<&str> = whole.split(',').collect();
        let grouped = match groups[..] {
            [first, ref more @ ..] => !more.is_empty() && (1..=3).contains(&first.len()) && !first.starts_with('0') && more.iter().all(|g| g.len() == 3),
            _ => false,
        };
        out += before;
        out += &if grouped { whole.replace(',', "") + &n[whole.len()..] } else { n.to_string() };
        rest = after;
    }
    out + rest
}

/// Between two digits a space can only part thousands: `10 000`, but not `2 3`.
fn spaced(s: &str) -> bool {
    let other = |c: char| !c.is_ascii_digit() && c != '.';
    let words: Vec<&str> = s.split_whitespace().collect();
    words.windows(2).all(|w| {
        let (a, b) = (w[0].rsplit(other).next().unwrap_or(""), w[1].split(other).next().unwrap_or(""));
        a.is_empty() || b.is_empty() || a.len() <= 3 && !a.contains('.') && b.split('.').next().is_some_and(|b| b.len() == 3)
    })
}

pub fn show(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    // What rounds away to nothing has no sign either: `1-0.9-0.1` is a hair below zero.
    if s == "-0" { "0" } else { s }.to_string()
}

struct P {
    c: Vec<char>,
    i: usize,
    depth: u32,
    repeat: Option<(usize, bool)>,
    zero: bool,
}

impl P {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        let ok = self.peek() == Some(c);
        self.i += ok as usize;
        ok
    }
    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let (mut v, _) = self.product()?;
        loop {
            let start = self.i;
            let subtract = self.eat('-');
            if !subtract && !self.eat('+') {
                self.depth -= 1;
                return Some(v);
            }
            let (mut rhs, percent) = self.product()?;
            if percent {
                rhs *= v;
            }
            if self.depth == 1 {
                self.repeat = Some((start, false));
            }
            v += if subtract { -rhs } else { rhs };
        }
    }
    fn product(&mut self) -> Option<(f64, bool)> {
        let mut v = self.unary()?;
        let single = self.i;
        loop {
            let start = self.i;
            let implicit = self.peek() == Some('(');
            if self.eat('*') || implicit {
                v *= self.unary()?
            } else if self.eat('/') {
                let divisor = self.unary()?;
                self.zero |= divisor == 0.;
                v /= divisor;
            } else {
                return Some((v, single == self.i && self.c[self.i - 1] == '%'));
            }
            if self.depth == 1 {
                self.repeat = Some((start, implicit));
            }
        }
    }
    fn unary(&mut self) -> Option<f64> {
        let mut neg = false;
        while let Some(c @ ('-' | '+')) = self.peek() {
            neg ^= c == '-';
            self.i += 1;
        }
        let v = self.power()?;
        Some(if neg { -v } else { v })
    }
    fn power(&mut self) -> Option<f64> {
        let mut b = self.atom()?;
        while self.eat('%') {
            b /= 100.0;
        }
        if self.eat('^') {
            if self.depth == 1 {
                self.repeat = Some((self.i - 1, false));
            }
            self.depth += 1;
            if self.depth > 64 {
                return None;
            }
            b = b.powf(self.unary()?);
            self.depth -= 1;
        }
        Some(b)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let s = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.i += 1;
        }
        if self.i > s {
            return self.c[s..self.i].iter().collect::<String>().parse().ok();
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        let name: String = self.c[s..self.i].iter().collect();
        match name.as_str() {
            "pi" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            _ => {}
        }
        if !self.eat('(') {
            return None;
        }
        let v = self.sum()?;
        if !self.eat(')') {
            return None;
        }
        Some(match name.as_str() {
            "sqrt" => v.sqrt(),
            "sin" => v.sin(),
            "cos" => v.cos(),
            "tan" => v.tan(),
            "ln" => v.ln(),
            "log" => v.log10(),
            "abs" => v.abs(),
            "round" => v.round(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn works() {
        let ok = |s: &str, v: &str| assert_eq!(eval(s, false).map(show).as_deref(), Some(v), "{s}");
        ok("2*(3+4)", "14");
        ok("2+3*4-1", "13");
        ok("-2^2", "-4");
        ok("15% of 80", "12");
        ok("80+15%", "92");
        ok("80−15%", "68");
        ok("80*15%", "12");
        ok("80+15% of 20", "83");
        ok("80+2*15%", "80.3");
        ok("80+(2*5)%", "88");
        assert!(calculate("1/0", false).is_err());
        assert!(calculate("sqrt(-1)", false).is_err());
        assert!(calculate("4+", false).is_err());
        for (q, repeated) in [("2+3*4", "26"), ("10-2", "6"), ("50+10%", "60.5"), ("2(3)", "18"), ("10/2", "2.5"), ("2^3", "512")] {
            let a = calculate(q, false).unwrap();
            assert_eq!(show(calculate(&(show(a.value) + &a.repeat), false).unwrap().value), repeated);
        }
        ok("1,5 * 2", "3");
        ok("0.1+0.2", "0.3");
        ok("sqrt(2)*10", "14.1421356237");
        ok("2(3)", "6");
        for bad in ["42", "disc", "3+", "1/0", "c++", "2026-", "x64"] {
            assert_eq!(eval(bad, false), None, "{bad}");
        }
        assert_eq!(eval(&"(".repeat(100_000), false), None);
        assert_eq!(eval(&"2^".repeat(100_000), false), None);
        ok("2^3^2", "512");
        ok("1-0.9-0.1", "0");
        ok("-sin(pi)", "0");
        ok("10 000 * 2", "20000");
        ok("1 000 000.5+1", "1000001.5");
        ok(" 2 * ( 3 + 4 ) ", "14");
        for bad in ["7 11", "2026 12", "10 000", "2 3*4", "4*2 3", "1.5 000+1", "1000 000+1"] {
            assert_eq!(eval(bad, false), None, "{bad}");
        }
    }
    #[test]
    fn commas() {
        for (s, point, comma) in [
            ("5,000+500", "5500", "505"),
            ("1,234.56*2", "2469.12", ""),
            ("1,000,000+1", "1000001", ""),
            ("1,00,000+1", "", ""),
            ("(2,000+1)*1,000", "2001000", "3"),
            ("1,5 * 2", "3", "3"),
            ("0,500*2", "1", "1"),
            ("1,5000*2", "3", "3"),
            ("1.234,500*2", "", ""),
            (",500*2", "1", "1"),
        ] {
            assert_eq!(eval(s, false).map(show).unwrap_or_default(), point, "{s}");
            assert_eq!(eval(s, true).map(show).unwrap_or_default(), comma, "{s} where decimals have a comma");
        }
    }
}
