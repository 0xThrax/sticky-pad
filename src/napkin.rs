//! Napkin math: work out a line that is a pure arithmetic expression.
//!
//! The result is display only. It is produced inside the editor's existing
//! Markdown rescan and never written into the note buffer or the file. A line
//! that is ordinary prose is left completely untouched, so the common case
//! returns nothing at all.
//!
//! Arithmetic is exact where it can be: numbers are kept as reduced rationals,
//! so `0.1 + 0.2` is `0.3` rather than a binary-float approximation. A result
//! that does not terminate, such as `1 / 3`, is rounded and flagged so the
//! caller can show it as an approximation instead of pretending it is exact.

use std::ops::Range;

use crate::markdown;

/// A trimmed expression longer than this is refused. A line that long is prose
/// or a paste, not a calculation someone is doing in a note.
const MAX_EXPRESSION: usize = 256;

/// How many significant digits an inexact result keeps before it is rounded.
const APPROX_SIGNIFICANT: usize = 12;

/// One line that reads as arithmetic, with the result to show after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// Byte range of the line in the buffer, without its newline.
    pub line: Range<usize>,
    /// Byte offset where the line ends, where the annotation is anchored.
    pub end: usize,
    /// The formatted result.
    pub text: String,
    /// Whether the result was rounded because the true value does not terminate.
    pub approx: bool,
}

/// Every line of `source` that is a pure arithmetic expression, in order.
///
/// A list item and a line in a code fence get no answer: `- 1200 + 300` is a
/// bullet, not a subtraction, and code is not a calculation.
pub fn answers(source: &str) -> Vec<Answer> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut fence = None;
    for line in source.split('\n') {
        let end = start + line.len();
        let in_code = fence.is_some();
        markdown::step_fence(&mut fence, line);
        let skip = in_code || fence.is_some() || markdown::list_prefix(line).is_some();
        if !skip && let Some((text, approx)) = evaluate(line) {
            out.push(Answer {
                line: start..end,
                end,
                text,
                approx,
            });
        }
        start = end + 1;
    }
    out
}

/// Evaluate `line` as arithmetic, or `None` when it is anything else.
///
/// Whitespace around the expression is ignored. The line must contain a real
/// operation, so a bare number is left alone rather than echoed back at itself.
/// Every failure is silent: a letter, a unit, a currency sign, a stray bracket,
/// an unbalanced parenthesis, a division by zero, and an expression that is
/// only operators all return `None`.
pub fn evaluate(line: &str) -> Option<(String, bool)> {
    let expression = line.trim();
    if expression.is_empty()
        || expression.len() > MAX_EXPRESSION
        || !contains_operation(expression)
        || has_unspaced_hyphen(expression)
    {
        return None;
    }
    let mut parser = Parser::new(expression);
    let value = parser.expression()?;
    parser.finish()?;
    format_value(&value)
}

/// Whether the expression does anything beyond state a single number.
///
/// A lone number, with or without a sign, has no answer to work out, so it is
/// not treated as a calculation. Any binary operator, or a `-` that is not the
/// leading sign, makes it one.
fn contains_operation(expression: &str) -> bool {
    let mut seen = false;
    for c in expression.chars() {
        match c {
            '+' | '*' | '/' | '×' | '÷' => return true,
            '-' if seen => return true,
            c if !c.is_whitespace() => seen = true,
            _ => {}
        }
    }
    false
}

/// Whether a `-` sits right between two digits, as in `2026-12-09` or
/// `555-1234`. Those are dates and phone numbers, not subtractions, so the
/// line gets no answer. `10 - 5` with spaces still works.
fn has_unspaced_hyphen(expression: &str) -> bool {
    let bytes = expression.as_bytes();
    bytes
        .windows(3)
        .any(|w| w[0].is_ascii_digit() && w[1] == b'-' && w[2].is_ascii_digit())
}

/// A recursive-descent parser over the characters of one line.
struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    /// `expr := term (('+' | '-') term)*`
    fn expression(&mut self) -> Option<Rational> {
        let mut value = self.term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    value = value.add(self.term()?)?;
                }
                Some('-') => {
                    self.pos += 1;
                    value = value.sub(self.term()?)?;
                }
                _ => return Some(value),
            }
        }
    }

    /// `term := unary (('*' | '/' | '×' | '÷') unary)*`
    fn term(&mut self) -> Option<Rational> {
        let mut value = self.unary()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('*') | Some('×') => {
                    self.pos += 1;
                    value = value.mul(self.unary()?)?;
                }
                Some('/') | Some('÷') => {
                    self.pos += 1;
                    value = value.div(self.unary()?)?;
                }
                _ => return Some(value),
            }
        }
    }

    /// `unary := ('+' | '-') unary | primary`
    fn unary(&mut self) -> Option<Rational> {
        self.skip_ws();
        match self.peek() {
            Some('+') => {
                self.pos += 1;
                self.unary()
            }
            Some('-') => {
                self.pos += 1;
                self.unary()?.neg()
            }
            _ => self.primary(),
        }
    }

    /// `primary := number | '(' expr ')'`
    fn primary(&mut self) -> Option<Rational> {
        self.skip_ws();
        match self.peek() {
            Some('(') => {
                self.pos += 1;
                let value = self.expression()?;
                self.skip_ws();
                if self.peek() != Some(')') {
                    return None;
                }
                self.pos += 1;
                Some(value)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => self.number(),
            _ => None,
        }
    }

    /// Fail unless the whole expression was consumed, so trailing junk refuses.
    fn finish(&mut self) -> Option<()> {
        self.skip_ws();
        (self.pos == self.chars.len()).then_some(())
    }

    /// A decimal number, with optional thousands separators and fraction.
    fn number(&mut self) -> Option<Rational> {
        let mut integer = Vec::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == ',' {
                integer.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        let integer = grouped_digits(&integer)?;

        let mut fractional = Vec::new();
        if self.peek() == Some('.') {
            self.pos += 1;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    fractional.push(c);
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        if integer.is_empty() && fractional.is_empty() {
            return None;
        }

        let mut num: i128 = 0;
        for &c in &integer {
            num = num.checked_mul(10)?.checked_add(digit(c))?;
        }
        let mut den: i128 = 1;
        for &c in &fractional {
            num = num.checked_mul(10)?.checked_add(digit(c))?;
            den = den.checked_mul(10)?;
        }
        Rational::new(num, den)
    }
}

fn digit(c: char) -> i128 {
    (c as u8 - b'0') as i128
}

/// Validate thousands grouping and return the digits without the commas.
///
/// No comma means any run of digits. With commas the first group is one to
/// three digits and every later group is exactly three, so `1,250,000` reads
/// but `1,25,000` and `1,,000` do not.
fn grouped_digits(chars: &[char]) -> Option<Vec<char>> {
    if chars.is_empty() {
        return Some(Vec::new());
    }
    let groups: Vec<&[char]> = chars.split(|&c| c == ',').collect();
    let mut digits = Vec::new();
    if groups.len() == 1 {
        for &c in groups[0] {
            if !c.is_ascii_digit() {
                return None;
            }
            digits.push(c);
        }
        return Some(digits);
    }
    for (ix, group) in groups.iter().enumerate() {
        if group.is_empty() || group.iter().any(|c| !c.is_ascii_digit()) {
            return None;
        }
        let length = group.len();
        if ix == 0 {
            if length > 3 {
                return None;
            }
        } else if length != 3 {
            return None;
        }
        digits.extend_from_slice(group);
    }
    Some(digits)
}

/// An exact rational number, kept reduced with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rational {
    num: i128,
    den: i128,
}

impl Rational {
    fn new(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (num, den) = if den < 0 {
            (num.checked_neg()?, den.checked_neg()?)
        } else {
            (num, den)
        };
        let common = gcd(num.unsigned_abs(), den as u128) as i128;
        Some(Self {
            num: num / common,
            den: den / common,
        })
    }

    /// `None` when the numerator is `i128::MIN`, which has no positive twin.
    fn neg(self) -> Option<Self> {
        Some(Self {
            num: self.num.checked_neg()?,
            den: self.den,
        })
    }

    fn add(self, other: Self) -> Option<Self> {
        let left = self.num.checked_mul(other.den)?;
        let right = other.num.checked_mul(self.den)?;
        Self::new(left.checked_add(right)?, self.den.checked_mul(other.den)?)
    }

    fn sub(self, other: Self) -> Option<Self> {
        let left = self.num.checked_mul(other.den)?;
        let right = other.num.checked_mul(self.den)?;
        Self::new(left.checked_sub(right)?, self.den.checked_mul(other.den)?)
    }

    fn mul(self, other: Self) -> Option<Self> {
        Self::new(
            self.num.checked_mul(other.num)?,
            self.den.checked_mul(other.den)?,
        )
    }

    fn div(self, other: Self) -> Option<Self> {
        if other.num == 0 {
            return None;
        }
        Self::new(
            self.num.checked_mul(other.den)?,
            self.den.checked_mul(other.num)?,
        )
    }
}

fn gcd(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Format a value as a person would write it, or `None` when it cannot be
/// shown at all (an integer too large to represent, or an overflowed scale).
///
/// Whole numbers never carry a trailing `.0`, large numbers are grouped with
/// commas, exact decimals keep every digit they have, and a value that does not
/// terminate is rounded to a fixed number of significant digits and flagged.
fn format_value(value: &Rational) -> Option<(String, bool)> {
    let negative = value.num < 0;
    let num = value.num.unsigned_abs();
    let den = value.den as u128;

    let integer = num / den;
    let remainder = num % den;
    if remainder == 0 {
        return Some((signed(&group(integer), negative), false));
    }

    if let Some(places) = terminating_places(den)
        && let Some(scale) = 10u128.checked_pow(places)
        && let Some(scaled) = num.checked_mul(scale)
    {
        let scaled = scaled / den;
        let whole = scaled / scale;
        let mut fraction = format!("{:0>width$}", scaled % scale, width = places as usize);
        while fraction.ends_with('0') {
            fraction.pop();
        }
        let mut text = group(whole);
        if !fraction.is_empty() {
            text.push('.');
            text.push_str(&fraction);
        }
        return Some((signed(&text, negative), false));
    }

    Some((
        signed(&round_decimal(num, den, APPROX_SIGNIFICANT), negative),
        true,
    ))
}

/// The number of decimal places needed for an exact decimal, when `den` is
/// `2^a * 5^b`; `None` when the value has no terminating decimal form.
fn terminating_places(mut den: u128) -> Option<u32> {
    let mut twos = 0;
    while den.is_multiple_of(2) {
        den /= 2;
        twos += 1;
    }
    let mut fives = 0;
    while den.is_multiple_of(5) {
        den /= 5;
        fives += 1;
    }
    (den == 1).then(|| twos.max(fives))
}

/// `num / den` to `significant` significant digits, rounded half up.
fn round_decimal(num: u128, den: u128, significant: usize) -> String {
    let integer = num / den;
    let mut remainder = num % den;
    let integer_digits = integer.to_string();
    let fraction_len = significant.saturating_sub(integer_digits.len());

    let mut fraction: Vec<u8> = Vec::with_capacity(fraction_len);
    let mut overflowed = false;
    for _ in 0..fraction_len {
        match remainder.checked_mul(10) {
            Some(scaled) => {
                fraction.push((scaled / den) as u8);
                remainder = scaled % den;
            }
            None => {
                overflowed = true;
                break;
            }
        }
    }

    let round_up = !overflowed
        && remainder
            .checked_mul(10)
            .is_some_and(|scaled| scaled / den >= 5);

    let mut digits: Vec<u8> = integer_digits.bytes().map(|b| b - b'0').collect();
    if round_up {
        let mut carry = true;
        for d in fraction.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == 9 {
                *d = 0;
            } else {
                *d += 1;
                carry = false;
            }
        }
        if carry {
            for d in digits.iter_mut().rev() {
                if !carry {
                    break;
                }
                if *d == 9 {
                    *d = 0;
                } else {
                    *d += 1;
                    carry = false;
                }
            }
            if carry {
                digits.insert(0, 1);
            }
        }
    }

    let whole: String = digits.iter().map(|d| char::from(b'0' + d)).collect();
    let mut text = group_str(&whole);
    let mut fraction: String = fraction.iter().map(|d| char::from(b'0' + d)).collect();
    while fraction.ends_with('0') {
        fraction.pop();
    }
    if !fraction.is_empty() {
        text.push('.');
        text.push_str(&fraction);
    }
    text
}

fn signed(text: &str, negative: bool) -> String {
    if negative {
        format!("-{text}")
    } else {
        text.to_string()
    }
}

/// Group an unsigned integer's decimal digits in threes.
fn group(n: u128) -> String {
    group_str(&n.to_string())
}

/// Group a run of decimal digits in threes, e.g. `1250000` to `1,250,000`.
fn group_str(digits: &str) -> String {
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (ix, c) in digits.chars().enumerate() {
        if ix > 0 && (len - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_phone_numbers_get_no_answer() {
        assert_eq!(evaluate("2026-12-09"), None);
        assert_eq!(evaluate("555-1234"), None);
        assert_eq!(
            evaluate("10 - 5"),
            Some(("5".into(), false)),
            "spaced minus works"
        );
        assert_eq!(
            evaluate("-5 + 3"),
            Some(("-2".into(), false)),
            "a leading sign works"
        );
    }

    #[test]
    fn list_items_and_fenced_lines_get_no_answer() {
        let source = "- 1200 + 300\n1. 2 + 2\n```\n1 + 1\n```\n3 * 4";
        let lines: Vec<&str> = answers(source)
            .iter()
            .map(|a| &source[a.line.clone()])
            .collect();
        assert_eq!(lines, vec!["3 * 4"]);
    }

    #[test]
    fn negating_the_smallest_value_gives_no_answer() {
        assert_eq!(
            evaluate("-(-1 - 170141183460469231731687303715884105727)"),
            None
        );
    }

    fn value(line: &str) -> Option<String> {
        evaluate(line).map(|(text, _)| text)
    }

    fn approximate(line: &str) -> Option<bool> {
        evaluate(line).map(|(_, approx)| approx)
    }

    #[test]
    fn precedence_is_respected() {
        assert_eq!(value("2 + 3 * 4").as_deref(), Some("14"));
        assert_eq!(value("2 * 3 + 4").as_deref(), Some("10"));
        assert_eq!(value("1200 * 3 + 40").as_deref(), Some("3,640"));
        assert_eq!(value("20 - 4 / 2").as_deref(), Some("18"));
    }

    #[test]
    fn parentheses_group_and_nest() {
        assert_eq!(value("(2 + 3) * 4").as_deref(), Some("20"));
        assert_eq!(value("2 * (3 + 4)").as_deref(), Some("14"));
        assert_eq!(value("((1 + 2) * (3 + 4))").as_deref(), Some("21"));
    }

    #[test]
    fn a_leading_minus_negates() {
        assert_eq!(value("-5 + 2").as_deref(), Some("-3"));
        assert_eq!(value("2 * -3").as_deref(), Some("-6"));
        assert_eq!(value("-2 * -3").as_deref(), Some("6"));
        assert_eq!(value("10 - -5").as_deref(), Some("15"));
    }

    #[test]
    fn thousands_separators_are_read() {
        assert_eq!(value("1,250,000 + 1").as_deref(), Some("1,250,001"));
        assert_eq!(value("1,000 * 1,000").as_deref(), Some("1,000,000"));
        assert_eq!(value("1250000.5 + 0").as_deref(), Some("1,250,000.5"));
    }

    #[test]
    fn typographic_operators_work() {
        assert_eq!(value("6 × 7").as_deref(), Some("42"));
        assert_eq!(value("10 ÷ 4").as_deref(), Some("2.5"));
        assert_eq!(value("6×7").as_deref(), Some("42"));
        assert_eq!(value("10÷4").as_deref(), Some("2.5"));
    }

    #[test]
    fn a_bare_number_is_not_a_calculation() {
        assert_eq!(value("1250000"), None);
        assert_eq!(value("3.14"), None);
        assert_eq!(value("-5"), None);
    }

    #[test]
    fn letters_and_words_are_refused() {
        assert_eq!(value("meet at 3 pm on the 12th"), None);
        assert_eq!(value("total 3 + 4"), None);
        assert_eq!(value("3 + 4 dollars"), None);
        assert_eq!(value("see note 5 - 2"), None);
    }

    #[test]
    fn currencies_units_and_other_punctuation_are_refused() {
        for line in [
            "$5 + 3",
            "€5 + 3",
            "5 + 3 usd",
            "5% + 3",
            "50%",
            "1:2 + 3",
            "[1 + 2]",
            "{1 + 2}",
            "1 + 2 = 3",
            "3 apples + 4",
            "1 + 2 # note",
            "1 + 2;",
        ] {
            assert_eq!(value(line), None, "{line:?} should be refused");
        }
    }

    #[test]
    fn malformed_expressions_are_refused() {
        for line in [
            "1 / 0",
            "1 ÷ 0",
            "5 / (3 - 3)",
            "(1 + 2",
            "1 + 2)",
            "",
            "   ",
            "+ - *",
            "1 +",
            "* 2",
            "()",
            ",",
            "1,,000",
            "1,00,000",
            "1.2.3",
            "1 2",
        ] {
            assert_eq!(value(line), None, "{line:?} should be refused");
        }
    }

    #[test]
    fn an_absurdly_long_expression_is_refused() {
        let long = format!("{}1", "1 + ".repeat(200));
        assert!(long.len() > MAX_EXPRESSION);
        assert_eq!(value(&long), None);
    }

    #[test]
    fn whole_numbers_never_keep_a_trailing_zero() {
        assert_eq!(value("1200 * 3").as_deref(), Some("3,600"));
        assert_eq!(value("4 / 2").as_deref(), Some("2"));
        assert_eq!(value("2.5 * 2").as_deref(), Some("5"));
        assert_eq!(value("10 / 4").as_deref(), Some("2.5"));
    }

    #[test]
    fn large_numbers_are_grouped_with_commas() {
        assert_eq!(value("1250000 + 0").as_deref(), Some("1,250,000"));
        assert_eq!(value("1000 * 1000").as_deref(), Some("1,000,000"));
        assert_eq!(value("999 + 0").as_deref(), Some("999"));
        assert_eq!(value("1000 - 1").as_deref(), Some("999"));
    }

    #[test]
    fn decimals_are_kept_exactly() {
        assert_eq!(value("0.1 + 0.2").as_deref(), Some("0.3"));
        assert_eq!(value("1.10 + 1.20").as_deref(), Some("2.3"));
        assert_eq!(value("1.5 + 2.25").as_deref(), Some("3.75"));
        assert_eq!(value("3.14159 * 1").as_deref(), Some("3.14159"));
        assert_eq!(value("0.25 * 4").as_deref(), Some("1"));
    }

    #[test]
    fn inexact_results_are_marked_approximate() {
        assert_eq!(approximate("1 / 3"), Some(true));
        assert_eq!(approximate("1 / 2"), Some(false));
        assert!(value("1 / 3").unwrap().starts_with("0.33333333"));
        assert!(value("2 / 3").unwrap().starts_with("0.66666666"));
        assert_eq!(value("1 / 8").as_deref(), Some("0.125"));
    }

    #[test]
    fn answers_are_located_by_line() {
        let source = "groceries\n1200 * 3 + 40\nmeet at 3 pm\n10 / 4";
        let found = answers(source);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].line, 10..23);
        assert_eq!(found[0].text, "3,640");
        assert_eq!(found[0].end, 23);
        assert_eq!(found[1].line, 37..43);
        assert_eq!(found[1].text, "2.5");
        assert_eq!(found[1].end, 43);
    }
}
