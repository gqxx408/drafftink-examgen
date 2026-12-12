//! 已校对 LaTeX → MathML 子集转换。目标是「十年后仍可被程序解析」，
//! 不是完整 TeX 引擎：覆盖分式、根号、上下标、希腊字母与常用运算符；
//! 未识别的命令原样保留为 <mi>，绝不静默丢弃内容。

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Command(String),
    LeftBrace,
    RightBrace,
    Caret,
    Underscore,
    Number(String),
    Ident(String),
    Symbol(String),
}

fn tokenize(input: &str) -> Vec<Token> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '\\' => {
                i += 1;
                let start = i;
                if i < chars.len() && chars[i].is_ascii_alphabetic() {
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    tokens.push(Token::Command(chars[start..i].iter().collect()));
                } else if i < chars.len() {
                    let symbol: String = chars[i].to_string();
                    i += 1;
                    tokens.push(Token::Command(symbol));
                }
            }
            '{' => {
                tokens.push(Token::LeftBrace);
                i += 1;
            }
            '}' => {
                tokens.push(Token::RightBrace);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            '_' => {
                tokens.push(Token::Underscore);
                i += 1;
            }
            c if c.is_ascii_digit() => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
                tokens.push(Token::Number(chars[start..i].iter().collect()));
            }
            c if c.is_alphabetic() => {
                tokens.push(Token::Ident(c.to_string()));
                i += 1;
            }
            c if c.is_whitespace() => i += 1,
            c => {
                tokens.push(Token::Symbol(c.to_string()));
                i += 1;
            }
        }
    }
    tokens
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn greek(command: &str) -> Option<&'static str> {
    Some(match command {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Omega" => "Ω",
        _ => return None,
    })
}

fn symbol(command: &str) -> Option<&'static str> {
    Some(match command {
        "times" | "cdot" => "·",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ne" | "neq" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "infty" => "∞",
        "sum" => "∑",
        "int" => "∫",
        "in" => "∈",
        "to" | "rightarrow" => "→",
        "ldots" | "dots" => "…",
        " " | "," | ";" | "!" => " ",
        _ => return None,
    })
}

fn wrap_row(inner: String) -> String {
    format!("<mrow>{inner}</mrow>")
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn take(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_expr(&mut self) -> String {
        let mut out = String::new();
        while self.pos < self.tokens.len() && self.peek() != Some(&Token::RightBrace) {
            if let Some(atom) = self.parse_atom_with_scripts() {
                out.push_str(&atom);
            }
        }
        out
    }

    fn parse_group(&mut self) -> String {
        if self.peek() == Some(&Token::LeftBrace) {
            self.take();
        }
        let inner = self.parse_expr();
        if self.peek() == Some(&Token::RightBrace) {
            self.take();
        }
        inner
    }

    fn parse_script(&mut self) -> String {
        if self.peek() == Some(&Token::LeftBrace) {
            self.parse_group()
        } else {
            self.parse_atom()
                .map(wrap_row)
                .unwrap_or_else(|| "<mrow></mrow>".to_owned())
        }
    }

    fn parse_atom_with_scripts(&mut self) -> Option<String> {
        let mut base = self.parse_atom()?;
        loop {
            match self.peek() {
                Some(Token::Caret) => {
                    self.take();
                    let script = self.parse_script();
                    base = format!("<msup>{}</msup>", wrap_row(base) + &script);
                }
                Some(Token::Underscore) => {
                    self.take();
                    let script = self.parse_script();
                    base = format!("<msub>{}</msub>", wrap_row(base) + &script);
                }
                _ => return Some(base),
            }
        }
    }

    fn parse_atom(&mut self) -> Option<String> {
        let token = self.take()?;
        Some(match token {
            Token::LeftBrace => wrap_row(self.parse_group()),
            Token::RightBrace => String::new(),
            Token::Number(value) => format!("<mn>{value}</mn>"),
            Token::Ident(value) => format!("<mi>{}</mi>", escape_xml(&value)),
            Token::Symbol(value) => format!("<mo>{}</mo>", escape_xml(&value)),
            Token::Caret | Token::Underscore => String::new(),
            Token::Command(command) => match command.as_str() {
                "frac" | "dfrac" | "tfrac" => {
                    let numerator = wrap_row(self.parse_group());
                    let denominator = wrap_row(self.parse_group());
                    format!("<mfrac>{numerator}{denominator}</mfrac>")
                }
                "sqrt" => {
                    let radicand = wrap_row(self.parse_group());
                    format!("<msqrt>{radicand}</msqrt>")
                }
                "text" | "mathrm" => {
                    let text = escape_xml(&self.parse_group());
                    format!("<mtext>{text}</mtext>")
                }
                "left" | "right" | "big" | "Big" => {
                    // 尺寸/定界命令不改变语义，跳过并取下一个 atom。
                    self.parse_atom().unwrap_or_default()
                }
                "binom" => {
                    let top = wrap_row(self.parse_group());
                    let bottom = wrap_row(self.parse_group());
                    format!("<mrow><mo>(</mo><mfrac>{top}{bottom}</mfrac><mo>)</mo></mrow>")
                }
                name if greek(name).is_some() => {
                    format!("<mi>{}</mi>", greek(name).unwrap_or_default())
                }
                name if symbol(name).is_some() => {
                    format!("<mo>{}</mo>", escape_xml(symbol(name).unwrap_or_default()))
                }
                name => format!("<mi>{}</mi>", escape_xml(&format!("\\{name}"))),
            },
        })
    }
}

/// 生成可独立嵌入 ODF content.xml 的 MathML 片段。
pub fn latex_to_mathml(latex: &str) -> String {
    let mut parser = Parser::new(tokenize(latex));
    let body = parser.parse_expr();
    format!("<math:math xmlns:math=\"http://www.w3.org/1998/Math/MathML\">{body}</math:math>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraction_and_sqrt_are_structural() {
        let mathml = latex_to_mathml(r"\frac{a}{b}+\sqrt{x}");
        assert!(mathml.contains("<mfrac>"));
        assert!(mathml.contains("<mi>a</mi>"));
        assert!(mathml.contains("<mi>b</mi>"));
        assert!(mathml.contains("<msqrt>"));
        assert!(mathml.contains("<mi>x</mi>"));
    }

    #[test]
    fn scripts_use_msup_and_msub() {
        let mathml = latex_to_mathml(r"x^{2}_{i}");
        assert!(mathml.contains("<msup>"));
        assert!(mathml.contains("<msub>"));
        assert!(mathml.contains("<mn>2</mn>"));
        assert!(mathml.contains("<mi>i</mi>"));
    }

    #[test]
    fn greek_and_operators_are_unicode() {
        let mathml = latex_to_mathml(r"\alpha \le \beta");
        assert!(mathml.contains("<mi>α</mi>"));
        assert!(mathml.contains("<mo>≤</mo>"));
        assert!(mathml.contains("<mi>β</mi>"));
    }

    #[test]
    fn unknown_command_is_kept_not_dropped() {
        let mathml = latex_to_mathml(r"\unsupported");
        assert!(mathml.contains("\\unsupported"));
    }

    #[test]
    fn xml_special_characters_are_escaped() {
        let mathml = latex_to_mathml("a<b");
        assert!(mathml.contains("&lt;"));
        assert!(!mathml.contains("a<b"));
    }

    #[test]
    fn formula_placeholder_never_becomes_mathml_node() {
        let mathml = latex_to_mathml("$$?$$");
        assert!(mathml.contains("<mo>$</mo>"));
        // 占位符没有对应的数学结构；API 层依据 reviewed_by 拦截，不在本层猜测。
        assert!(!mathml.contains("<mfrac>"));
    }
}
