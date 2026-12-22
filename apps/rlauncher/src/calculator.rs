//! Arithmetic typed into the launcher, such as `2 + 2`, `120 - 15%`,
//! `18% of 250`, `sqrt(2) * 3` or `1,250,000 / 4 + 12k`. The result is the
//! first row, and Enter copies it.

use crate::item::Item;

/// Brackets and signs nested deeper than this are not a calculation anyone
/// typed, and following them further would exhaust the stack.
const MAX_DEPTH: usize = 64;
/// Digits shown in all; an f64 holds about fifteen it can be trusted with.
const SIGNIFICANT_DIGITS: i32 = 14;
const MAX_DECIMALS: i32 = 10;
/// Outside this range a result is written like `1.5e20`.
const PLAIN_RANGE: std::ops::Range<f64> = 1e-9..1e15;
const GROUP_SIZE: usize = 3;
/// 170! is the largest an f64 holds.
const MAX_FACTORIAL: f64 = 170.0;

/// The row for `query` when it is a calculation.
pub fn item_for(query: &str) -> Option<Item> {
    let value = evaluate(query)?;
    Some(Item::calculation(query.trim(), &grouped(value), &plain(value)))
}

/// The value of `text` if it is a calculation. A bare number is not one, so
/// typing `2024` still only searches, and nor is a date or a phone number.
pub fn evaluate(text: &str) -> Option<f64> {
    if is_dashed_number(text.trim()) {
        return None;
    }
    let mut parser = Parser { rest: text.trim(), operations: 0, depth: 0 };
    let value = parser.sum()?.value;
    let is_calculation = parser.rest.is_empty() && parser.operations > 0 && value.is_finite();
    is_calculation.then_some(value)
}

/// A value on its way through the expression. A term that is only a
/// percentage, such as the `15%` in `120 - 15%`, means a share of what it is
/// added to or taken from.
#[derive(Clone, Copy)]
struct Operand {
    value: f64,
    is_percentage: bool,
}

impl Operand {
    fn plain(value: f64) -> Self {
        Self { value, is_percentage: false }
    }
}

struct Parser<'a> {
    rest: &'a str,
    /// How many operators and functions were applied.
    operations: usize,
    depth: usize,
}

impl Parser<'_> {
    fn sum(&mut self) -> Option<Operand> {
        let mut total = self.product()?;
        loop {
            let sign = if self.take('+') {
                1.0
            } else if self.take('-') {
                -1.0
            } else {
                return Some(total);
            };
            let term = self.product()?;
            let amount = if term.is_percentage { total.value * term.value } else { term.value };
            total = Operand::plain(total.value + sign * amount);
            self.operations += 1;
        }
    }

    fn product(&mut self) -> Option<Operand> {
        let mut total = self.signed()?;
        while let Some(operator) = self.take_product_operator() {
            let factor = self.signed()?.value;
            total = Operand::plain(operator.apply(total.value, factor));
            self.operations += 1;
        }
        Some(total)
    }

    fn take_product_operator(&mut self) -> Option<ProductOperator> {
        if self.take('*') || self.take('×') || self.take_word("x") || self.take_word("of") {
            Some(ProductOperator::Times)
        } else if self.take('/') || self.take('÷') {
            Some(ProductOperator::Divide)
        } else if self.take_word("mod") || self.take_remainder_sign() {
            Some(ProductOperator::Remainder)
        } else {
            None
        }
    }

    /// A `%` with a value after it is a remainder, as in `10 % 3`; one
    /// without is a percentage and was taken with its number.
    fn take_remainder_sign(&mut self) -> bool {
        self.percent_sign_is_remainder() && self.take('%')
    }

    fn percent_sign_is_remainder(&mut self) -> bool {
        self.skip_blanks();
        let Some(after) = self.rest.strip_prefix('%') else {
            return false;
        };
        starts_a_value(after.trim_start())
    }

    /// Any number of signs in front of a power, so `-2^2` is `-(2^2)`.
    fn signed(&mut self) -> Option<Operand> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let operand = if self.take('-') {
            self.signed().map(|operand| Operand { value: -operand.value, ..operand })
        } else if self.take('+') {
            self.signed()
        } else {
            self.power()
        };
        self.depth -= 1;
        operand
    }

    fn power(&mut self) -> Option<Operand> {
        let base = self.percentage()?;
        if !(self.take_word("**") || self.take('^')) {
            return Some(base);
        }
        let exponent = self.signed()?.value;
        self.operations += 1;
        Some(Operand::plain(base.value.powf(exponent)))
    }

    fn percentage(&mut self) -> Option<Operand> {
        let value = self.factorial()?;
        if self.percent_sign_is_remainder() || !self.take('%') {
            return Some(Operand::plain(value));
        }
        self.operations += 1;
        Some(Operand { value: value / 100.0, is_percentage: true })
    }

    /// `5!`, for whole numbers small enough that the answer is exact
    /// enough to be worth showing.
    fn factorial(&mut self) -> Option<f64> {
        let value = self.primary()?;
        if !self.take('!') {
            return Some(value);
        }
        self.operations += 1;
        let whole = value >= 0.0 && value.fract() == 0.0 && value <= MAX_FACTORIAL;
        whole.then(|| (2..=value as u32).map(f64::from).product())
    }

    fn primary(&mut self) -> Option<f64> {
        self.skip_blanks();
        if self.take('(') {
            let inner = self.sum()?.value;
            return self.take(')').then_some(inner);
        }
        match self.rest.chars().next()? {
            first if first.is_ascii_digit() || first == '.' => self.number(),
            first if first.is_ascii_alphabetic() => self.named(),
            _ => None,
        }
    }

    /// A number, which may set its thousands apart with commas as a
    /// receipt does and end in `k` for thousands as the expense notes do.
    fn number(&mut self) -> Option<f64> {
        let length = number_length(self.rest);
        let (digits, rest) = self.rest.split_at(length);
        self.rest = rest;
        let value: f64 = digits.replace(',', "").parse().ok()?;
        let thousands = rest.strip_prefix(['k', 'K']).filter(|after| !after.starts_with(char::is_alphanumeric));
        match thousands {
            Some(after) => {
                self.rest = after;
                Some(value * 1000.0)
            }
            None => Some(value),
        }
    }

    /// A constant, or a function applied to what is in its brackets.
    fn named(&mut self) -> Option<f64> {
        let length = self.rest.find(|next: char| !next.is_ascii_alphabetic()).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(length);
        self.rest = rest;
        let name = name.to_ascii_lowercase();
        if let Some(value) = constant(&name) {
            return Some(value);
        }
        let function = function(&name)?;
        let argument = self.take('(').then(|| self.sum()).flatten()?.value;
        self.operations += 1;
        self.take(')').then(|| function(argument))
    }

    fn skip_blanks(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, wanted: char) -> bool {
        self.skip_blanks();
        let Some(rest) = self.rest.strip_prefix(wanted) else {
            return false;
        };
        self.rest = rest;
        true
    }

    /// Takes `word` unless it is only the start of a longer name.
    fn take_word(&mut self, word: &str) -> bool {
        self.skip_blanks();
        let Some(rest) = self.rest.strip_prefix(word) else {
            return false;
        };
        let is_whole = !word.ends_with(char::is_alphabetic) || !rest.starts_with(char::is_alphabetic);
        if is_whole {
            self.rest = rest;
        }
        is_whole
    }
}

#[derive(Clone, Copy)]
enum ProductOperator {
    Times,
    Divide,
    Remainder,
}

impl ProductOperator {
    fn apply(self, left: f64, right: f64) -> f64 {
        match self {
            Self::Times => left * right,
            Self::Divide => left / right,
            Self::Remainder => left % right,
        }
    }
}

/// Whole numbers joined by dashes with no spaces, such as `2026-12-22`,
/// `2024-01` or `0770-123-4567`: a date or a phone number being searched
/// for, not a sum. Two dashes, or a part with a leading zero, tell it from
/// a quick `10-3`.
fn is_dashed_number(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let all_digits = parts.iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    let leading_zero = parts.iter().any(|part| part.len() > 1 && part.starts_with('0'));
    all_digits && parts.len() > 1 && (parts.len() > 2 || leading_zero)
}

/// Whether `text` begins with something that has a value: a number, a
/// bracket, or the name of a constant or function. `of` and `mod` do not.
fn starts_a_value(text: &str) -> bool {
    let name_length = text.find(|next: char| !next.is_ascii_alphabetic()).unwrap_or(text.len());
    let name = text[..name_length].to_ascii_lowercase();
    let is_named_value = constant(&name).is_some() || function(&name).is_some();
    is_named_value || text.starts_with(|first: char| first.is_ascii_digit() || first == '(' || first == '.')
}

/// How many bytes at the start of `text` are one number: digits, with
/// commas only between groups of three, an optional fraction and an optional
/// exponent.
fn number_length(text: &str) -> usize {
    let digits = |from: usize| text[from..].bytes().take_while(u8::is_ascii_digit).count();
    let mut length = digits(0);
    if (1..=GROUP_SIZE).contains(&length) {
        while text[length..].starts_with(',') && digits(length + 1) == GROUP_SIZE {
            length += 1 + GROUP_SIZE;
        }
    }
    if text[length..].starts_with('.') {
        length += 1 + digits(length + 1);
    }
    length + exponent_length(&text[length..])
}

/// An exponent counts only when digits follow the `e`, so the `e` in `2e`
/// is left for whatever comes next.
fn exponent_length(text: &str) -> usize {
    let Some(after_e) = text.strip_prefix(['e', 'E']) else {
        return 0;
    };
    let unsigned = after_e.strip_prefix(['+', '-']).unwrap_or(after_e);
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 { 0 } else { text.len() - unsigned.len() + digits }
}

fn constant(name: &str) -> Option<f64> {
    match name {
        "pi" => Some(std::f64::consts::PI),
        "e" => Some(std::f64::consts::E),
        _ => None,
    }
}

/// Angles are in radians; `log` is base ten and `ln` is natural.
fn function(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "sqrt" => f64::sqrt,
        "abs" => f64::abs,
        "round" => f64::round,
        "floor" => f64::floor,
        "ceil" => f64::ceil,
        "sin" => f64::sin,
        "cos" => f64::cos,
        "tan" => f64::tan,
        "ln" => f64::ln,
        "log" => f64::log10,
        _ => return None,
    })
}

/// The result as it is copied: digits only, without the noise binary
/// fractions leave behind, so `0.1 + 0.2` is `0.3`.
pub fn plain(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude != 0.0 && !PLAIN_RANGE.contains(&magnitude) {
        return format!("{value:e}");
    }
    let whole_digits = if magnitude < 1.0 { 1 } else { magnitude.log10().floor() as i32 + 1 };
    let decimals = (SIGNIFICANT_DIGITS - whole_digits).clamp(0, MAX_DECIMALS) as usize;
    let fixed = format!("{value:.decimals$}");
    let trimmed = if fixed.contains('.') { fixed.trim_end_matches('0').trim_end_matches('.') } else { &fixed };
    if trimmed == "-0" { "0".to_owned() } else { trimmed.to_owned() }
}

/// The result as it is shown: `plain` with the thousands set apart.
pub fn grouped(value: f64) -> String {
    let plain = plain(value);
    if plain.contains('e') {
        return plain;
    }
    let (sign, unsigned) = if let Some(rest) = plain.strip_prefix('-') { ("-", rest) } else { ("", plain.as_str()) };
    let (whole, fraction) = unsigned.split_at(unsigned.find('.').unwrap_or(unsigned.len()));
    format!("{sign}{}{fraction}", with_separators(whole))
}

fn with_separators(digits: &str) -> String {
    let mut grouped = String::with_capacity(digits.len() + digits.len() / GROUP_SIZE);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(GROUP_SIZE) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str) -> String {
        evaluate(text).map(plain).unwrap_or_else(|| "not a calculation".to_owned())
    }

    #[test]
    fn the_four_operations_follow_the_usual_order() {
        assert_eq!(result("2 + 2"), "4");
        assert_eq!(result("2+3*4"), "14");
        assert_eq!(result("(2 + 3) * 4"), "20");
        assert_eq!(result("10 / 4"), "2.5");
        assert_eq!(result("7 - 10"), "-3");
        assert_eq!(result("6 × 7 ÷ 2"), "21");
    }

    #[test]
    fn powers_bind_tighter_than_signs_and_group_to_the_right() {
        assert_eq!(result("2 ^ 10"), "1024");
        assert_eq!(result("2 ** 3"), "8");
        assert_eq!(result("-2 ^ 2"), "-4");
        assert_eq!(result("2 ^ -1"), "0.5");
        assert_eq!(result("2 ^ 3 ^ 2"), "512");
    }

    #[test]
    fn percentages_are_a_share_of_what_they_change() {
        assert_eq!(result("120 - 15%"), "102");
        assert_eq!(result("80 + 25%"), "100");
        assert_eq!(result("18% of 250"), "45");
        assert_eq!(result("50%"), "0.5");
        assert_eq!(result("200 * 10%"), "20");
    }

    #[test]
    fn a_percent_sign_before_a_value_is_a_remainder() {
        assert_eq!(result("10 % 3"), "1");
        assert_eq!(result("10 mod 4"), "2");
        assert_eq!(result("17 % (2 + 3)"), "2");
        assert_eq!(result("5% % 2"), "0.05");
        assert_eq!(result("7 % pi"), "0.7168146928");
    }

    #[test]
    fn functions_and_constants_are_understood() {
        assert_eq!(result("sqrt(16) + 1"), "5");
        assert_eq!(result("SQRT(2) ^ 2"), "2");
        assert_eq!(result("round(2.5) + floor(2.9) + ceil(2.1) + abs(-1)"), "9");
        assert_eq!(result("2 * pi"), "6.2831853072");
        assert_eq!(result("ln(e)"), "1");
        assert_eq!(result("log(1000)"), "3");
        assert_eq!(result("cos(0) + sin(0) + tan(0)"), "1");
    }

    #[test]
    fn numbers_may_have_fractions_and_exponents() {
        assert_eq!(result(".5 + .25"), "0.75");
        assert_eq!(result("1.5e3 + 1"), "1501");
        assert_eq!(result("2E-2 * 100"), "2");
        assert_eq!(result("0.1 + 0.2"), "0.3");
        assert_eq!(result("1 / 3"), "0.3333333333");
    }

    #[test]
    fn amounts_may_be_written_as_on_a_receipt_or_in_the_expense_notes() {
        assert_eq!(result("1,250,000 / 4"), "312500");
        assert_eq!(result("12k + 7.5k"), "19500");
        assert_eq!(result("3K * 2"), "6000");
        assert_eq!(result("1,000.5 + 1"), "1001.5");
        // A comma that does not set three digits apart is not part of a number.
        for text in ["1,25 + 1", "1,2345 + 1", "1234,567 + 1", "12kg + 1", "12k", "1,000"] {
            assert_eq!(evaluate(text), None, "{text:?}");
        }
    }

    #[test]
    fn x_multiplies_and_an_exclamation_mark_is_a_factorial() {
        assert_eq!(result("3 x 4"), "12");
        assert_eq!(result("3x4"), "12");
        assert_eq!(result("5!"), "120");
        assert_eq!(result("0! + 3! * 2"), "13");
        assert_eq!(result("2 ^ 3!"), "64");
        for text in ["2.5!", "(-3)!", "171!", "x 3", "3 xy 4"] {
            assert_eq!(evaluate(text), None, "{text:?}");
        }
    }

    #[test]
    fn ordinary_searches_are_not_calculations() {
        for text in ["", "2024", "-5", "(7)", "pi", "report", "e", "notes 2+2", "2 +", "3 3", "sqrt", "max(1)"] {
            assert_eq!(evaluate(text), None, "{text:?}");
        }
        for text in ["1 / 0", "(2 + 3", "2 + 3)", "2 ^^ 3", "1e999 * 2", "ln(-1)"] {
            assert_eq!(evaluate(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_date_or_a_phone_number_is_not_a_sum() {
        for text in ["2026-12-22", "2024-01", "0770-123-4567", " 2026-12-22 "] {
            assert_eq!(evaluate(text), None, "{text:?}");
        }
        assert_eq!(evaluate("10-3"), Some(7.0));
        assert_eq!(evaluate("2026 - 12 - 22"), Some(1992.0));
    }

    #[test]
    fn deep_nesting_is_refused_instead_of_overflowing() {
        let brackets = format!("{}1{} + 1", "(".repeat(5000), ")".repeat(5000));
        assert_eq!(evaluate(&brackets), None);
        assert_eq!(evaluate(&format!("{}1 + 1", "-".repeat(5000))), None);
        assert_eq!(result("((((1)))) + 1"), "2");
    }

    #[test]
    fn results_are_written_without_noise() {
        assert_eq!(plain(-0.0), "0");
        assert_eq!(plain(1234567.0), "1234567");
        assert_eq!(plain(100.0), "100");
        assert_eq!(plain(0.000001234), "0.000001234");
        assert_eq!(plain(2f64.powi(64)), "1.8446744073709552e19");
        assert_eq!(plain(1e-12), "1e-12");
    }

    #[test]
    fn shown_results_set_the_thousands_apart() {
        assert_eq!(grouped(1234567.891), "1,234,567.891");
        assert_eq!(grouped(-1000.0), "-1,000");
        assert_eq!(grouped(999.0), "999");
        assert_eq!(grouped(0.123456), "0.123456");
        assert_eq!(grouped(1e20), "1e20");
    }

    #[test]
    fn the_row_shows_the_grouped_result_and_copies_the_plain_one() {
        let item = item_for(" 1000 * 1234.5 ").unwrap();
        assert_eq!(
            (item.title.as_str(), item.subtitle.as_str(), item.target.as_str()),
            ("1,234,500", "1000 * 1234.5", "1234500")
        );
        assert_eq!(item_for("readme"), None);
    }
}
