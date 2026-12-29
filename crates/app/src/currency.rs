//! Amounts of money as tdesktop writes them (`Ui::FillAmountAndCurrency` with
//! the rules of `ui/text/format_values.cpp`).

/// `CurrencyRule`: the code, the international name, the separators of
/// thousands (`\0`: none) and decimals, whether the name stands at the left,
/// a space beside it, the exponent.
type Rule = (&'static str, &'static str, char, char, bool, bool, u32);

/// A currency tdesktop has no rule for.
const DEFAULT: Rule = ("", "", ',', '.', true, false, 2);

#[rustfmt::skip]
const RULES: &[Rule] = &[
    ("AED", "", ',', '.', true, true, 2),
    ("AFN", "", ',', '.', true, false, 2),
    ("ALL", "", '.', ',', false, false, 2),
    ("AMD", "", ',', '.', false, true, 2),
    ("ARS", "", '.', ',', true, true, 2),
    ("AUD", "AU$", ',', '.', true, false, 2),
    ("AZN", "", ' ', ',', false, true, 2),
    ("BAM", "", '.', ',', false, true, 2),
    ("BDT", "", ',', '.', true, true, 2),
    ("BGN", "", ' ', ',', false, true, 2),
    ("BHD", "", ',', '.', true, true, 3),
    ("BND", "", '.', ',', true, false, 2),
    ("BOB", "", '.', ',', true, true, 2),
    ("BRL", "R$", '.', ',', true, true, 2),
    ("BYN", "", ' ', ',', false, true, 2),
    ("CAD", "CA$", ',', '.', true, false, 2),
    ("CHF", "", '\'', '.', false, true, 2),
    ("CLP", "", '.', ',', true, true, 0),
    ("CNY", "CN¥", ',', '.', true, false, 2),
    ("COP", "", '.', ',', true, true, 2),
    ("CRC", "", '.', ',', true, false, 2),
    ("CZK", "", ' ', ',', false, true, 2),
    ("DKK", "", '\0', ',', false, true, 2),
    ("DOP", "", ',', '.', true, false, 2),
    ("DZD", "", ',', '.', true, true, 2),
    ("EGP", "", ',', '.', true, true, 2),
    ("ETB", "", ',', '.', true, false, 2),
    ("EUR", "€", ' ', ',', false, true, 2),
    ("GBP", "£", ',', '.', true, false, 2),
    ("GEL", "", ' ', ',', false, true, 2),
    ("GHS", "", ',', '.', true, false, 2),
    ("GTQ", "", ',', '.', true, false, 2),
    ("HKD", "HK$", ',', '.', true, false, 2),
    ("HNL", "", ',', '.', true, true, 2),
    ("HRK", "", '.', ',', false, true, 2),
    ("HUF", "", ' ', ',', false, true, 2),
    ("IDR", "", '.', ',', true, false, 2),
    ("ILS", "₪", ',', '.', true, true, 2),
    ("INR", "₹", ',', '.', true, false, 2),
    ("IQD", "", ',', '.', true, true, 3),
    ("IRR", "", ',', '/', false, true, 2),
    ("ISK", "", '.', ',', false, true, 0),
    ("JMD", "", ',', '.', true, false, 2),
    ("JOD", "", ',', '.', true, false, 3),
    ("JPY", "¥", ',', '.', true, false, 0),
    ("KES", "", ',', '.', true, false, 2),
    ("KGS", "", ' ', '-', false, true, 2),
    ("KRW", "₩", ',', '.', true, false, 0),
    ("KZT", "", ' ', '-', true, false, 2),
    ("LBP", "", ',', '.', true, true, 2),
    ("LKR", "", ',', '.', true, true, 2),
    ("MAD", "", ',', '.', true, true, 2),
    ("MDL", "", ',', '.', false, true, 2),
    ("MMK", "", ',', '.', true, false, 2),
    ("MNT", "", ' ', ',', true, false, 2),
    ("MOP", "", ',', '.', true, false, 2),
    ("MUR", "", ',', '.', true, false, 2),
    ("MVR", "", ',', '.', false, true, 2),
    ("MXN", "MX$", ',', '.', true, false, 2),
    ("MYR", "", ',', '.', true, false, 2),
    ("MZN", "", ',', '.', true, false, 2),
    ("NGN", "", ',', '.', true, false, 2),
    ("NIO", "", ',', '.', true, true, 2),
    ("NOK", "", ' ', ',', true, true, 2),
    ("NPR", "", ',', '.', true, false, 2),
    ("NZD", "NZ$", ',', '.', true, false, 2),
    ("PAB", "", ',', '.', true, true, 2),
    ("PEN", "", ',', '.', true, true, 2),
    ("PHP", "", ',', '.', true, false, 2),
    ("PKR", "", ',', '.', true, false, 2),
    ("PLN", "", ' ', ',', false, true, 2),
    ("PYG", "", '.', ',', true, true, 0),
    ("QAR", "", ',', '.', true, true, 2),
    ("RON", "", '.', ',', false, true, 2),
    ("RSD", "", '.', ',', false, true, 2),
    ("RUB", "", ' ', ',', false, true, 2),
    ("SAR", "", ',', '.', true, true, 2),
    ("SEK", "", '.', ',', false, true, 2),
    ("SGD", "", ',', '.', true, false, 2),
    ("SYP", "", ',', '.', true, true, 2),
    ("THB", "฿", ',', '.', true, false, 2),
    ("TJS", "", ' ', ';', false, true, 2),
    ("TRY", "", '.', ',', false, true, 2),
    ("TTD", "", ',', '.', true, false, 2),
    ("TWD", "NT$", ',', '.', true, false, 2),
    ("TZS", "", ',', '.', true, false, 2),
    ("UAH", "", ' ', ',', false, false, 2),
    ("UGX", "", ',', '.', true, false, 0),
    ("USD", "$", ',', '.', true, false, 2),
    ("UYU", "", '.', ',', true, true, 2),
    ("UZS", "", ' ', ',', false, true, 2),
    ("VEF", "", '.', ',', true, true, 2),
    ("VND", "₫", '.', ',', false, true, 0),
    ("YER", "", ',', '.', true, true, 2),
    ("ZAR", "", ',', '.', true, true, 2),
];

/// `FillAmountAndCurrency`: "$4.99", "1 495,00 RUB".
pub fn format(amount: i64, currency: &str) -> String {
    let rule = RULES.iter().find(|r| r.0 == currency).unwrap_or(&DEFAULT);
    let &(_, name, thousands, decimal, left, space, exponent) = rule;
    let name = if name.is_empty() { currency } else { name };
    let unit = 10_u64.pow(exponent);
    let value = amount.unsigned_abs();
    let whole = (value / unit).to_string();
    let mut number = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) && thousands != '\0' {
            number.push(thousands);
        }
        number.push(digit);
    }
    if exponent > 0 {
        number.push(decimal);
        number.push_str(&format!(
            "{:0width$}",
            value % unit,
            width = exponent as usize
        ));
    }
    let minus = if amount < 0 { "\u{2212}" } else { "" };
    let space = if space { " " } else { "" };
    if left {
        format!("{minus}{name}{space}{number}")
    } else {
        format!("{minus}{number}{space}{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn amounts() {
        assert_eq!(format(500, "USD"), "$5.00");
        assert_eq!(format(149_500, "RUB"), "1 495,00 RUB");
        assert_eq!(format(12_458, "RUB"), "124,58 RUB");
        assert_eq!(format(1_234_567, "JPY"), "\u{a5}1,234,567");
        assert_eq!(format(-150, "EUR"), "\u{2212}1,50 \u{20ac}");
        assert_eq!(format(1_005, "XYZ"), "XYZ10.05");
    }
}
