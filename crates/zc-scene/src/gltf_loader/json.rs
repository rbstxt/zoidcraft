use super::*;

#[derive(Debug, Clone)]
pub(crate) enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(HashMap<String, JsonValue>),
}

impl JsonValue {
    pub(crate) fn as_object(&self) -> Option<&HashMap<String, JsonValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub(crate) fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(arr) => Some(arr),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn as_usize(&self) -> Option<usize> {
        let n = self.as_f64()?;
        if n < 0.0 || n.fract() != 0.0 || n > usize::MAX as f64 {
            return None;
        }
        Some(n as usize)
    }

    pub(crate) fn as_u32(&self) -> Option<u32> {
        let n = self.as_f64()?;
        if n < 0.0 || n.fract() != 0.0 || n > u32::MAX as f64 {
            return None;
        }
        Some(n as u32)
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&JsonValue> {
        self.as_object()?.get(key)
    }
}

pub(crate) struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    pub(crate) fn new(input: &'a str) -> Self {
        let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
        Self {
            bytes: trimmed.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    pub(crate) fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    pub(crate) fn parse_root(&mut self) -> Result<JsonValue, GltfLoadError> {
        self.skip_ws();
        let val = self.parse_value()?;
        self.skip_ws();
        if self.pos < self.bytes.len() {
            return Err(GltfLoadError::InvalidJson(format!(
                "trailing bytes at offset {}",
                self.pos
            )));
        }
        Ok(val)
    }

    pub(crate) fn parse_value(&mut self) -> Result<JsonValue, GltfLoadError> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(GltfLoadError::InvalidJson(String::from("unexpected EOF")));
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.expect_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.expect_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.expect_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(GltfLoadError::InvalidJson(format!(
                "unexpected byte 0x{other:02X} at offset {}",
                self.pos
            ))),
        }
    }

    pub(crate) fn expect_literal(
        &mut self,
        lit: &[u8],
        val: JsonValue,
    ) -> Result<JsonValue, GltfLoadError> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(GltfLoadError::InvalidJson(format!(
                "invalid literal at offset {}",
                self.pos
            )))
        }
    }

    pub(crate) fn parse_object(&mut self) -> Result<JsonValue, GltfLoadError> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(GltfLoadError::InvalidJson(String::from(
                "nesting depth exceeded",
            )));
        }
        self.depth += 1;
        self.pos += 1; // '{'
        let mut map = HashMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(GltfLoadError::InvalidJson(format!(
                    "expected object key at offset {}",
                    self.pos
                )));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(GltfLoadError::InvalidJson(format!(
                    "expected ':' at offset {}",
                    self.pos
                )));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => {
                    return Err(GltfLoadError::InvalidJson(format!(
                        "expected ',' or '}}' at offset {}",
                        self.pos
                    )));
                }
            }
        }
    }

    pub(crate) fn parse_array(&mut self) -> Result<JsonValue, GltfLoadError> {
        if self.depth >= MAX_JSON_DEPTH {
            return Err(GltfLoadError::InvalidJson(String::from(
                "nesting depth exceeded",
            )));
        }
        self.depth += 1;
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(arr));
        }
        loop {
            let val = self.parse_value()?;
            arr.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Array(arr));
                }
                _ => {
                    return Err(GltfLoadError::InvalidJson(format!(
                        "expected ',' or ']' at offset {}",
                        self.pos
                    )));
                }
            }
        }
    }

    pub(crate) fn parse_hex4(&mut self) -> Result<u16, GltfLoadError> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(GltfLoadError::InvalidJson(String::from(
                "truncated \\u escape",
            )));
        };
        let mut val = 0_u16;
        for &b in slice {
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => {
                    return Err(GltfLoadError::InvalidJson(String::from(
                        "invalid hex digit in \\u escape",
                    )));
                }
            };
            val = (val << 4) | digit;
        }
        self.pos += 4;
        Ok(val)
    }

    pub(crate) fn parse_string(&mut self) -> Result<String, GltfLoadError> {
        self.pos += 1; // opening '"'
        let fast_start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b'"' {
                let s = std::str::from_utf8(&self.bytes[fast_start..self.pos]).map_err(|_| {
                    GltfLoadError::InvalidJson(String::from("invalid UTF-8 in string"))
                })?;
                self.pos += 1;
                return Ok(s.to_owned());
            }
            if b == b'\\' || b < 0x20 {
                break;
            }
            self.pos += 1;
        }

        let mut out = String::new();
        if self.pos > fast_start {
            let prefix = std::str::from_utf8(&self.bytes[fast_start..self.pos])
                .map_err(|_| GltfLoadError::InvalidJson(String::from("invalid UTF-8 in string")))?;
            out.push_str(prefix);
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(&esc) = self.bytes.get(self.pos) else {
                        return Err(GltfLoadError::InvalidJson(String::from(
                            "unterminated escape",
                        )));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(GltfLoadError::InvalidJson(String::from(
                                        "missing low surrogate",
                                    )));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(GltfLoadError::InvalidJson(String::from(
                                        "invalid low surrogate",
                                    )));
                                }
                                let cp = 0x10000
                                    + ((u32::from(code) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                let ch = char::from_u32(cp).ok_or_else(|| {
                                    GltfLoadError::InvalidJson(String::from(
                                        "invalid unicode scalar",
                                    ))
                                })?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(u32::from(code)).ok_or_else(|| {
                                    GltfLoadError::InvalidJson(String::from(
                                        "invalid unicode scalar",
                                    ))
                                })?;
                                out.push(ch);
                            }
                        }
                        _ => {
                            return Err(GltfLoadError::InvalidJson(format!(
                                "invalid escape byte 0x{esc:02X}"
                            )));
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(GltfLoadError::InvalidJson(String::from(
                        "unescaped control character in string",
                    )));
                }
                _ => {
                    let start = self.pos;
                    while let Some(&c) = self.bytes.get(self.pos) {
                        if c == b'"' || c == b'\\' || c < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    let chunk =
                        std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| {
                            GltfLoadError::InvalidJson(String::from("invalid UTF-8 in string"))
                        })?;
                    out.push_str(chunk);
                }
            }
        }
        Err(GltfLoadError::InvalidJson(String::from(
            "unterminated string",
        )))
    }

    pub(crate) fn parse_number(&mut self) -> Result<JsonValue, GltfLoadError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut has_digits = false;
        while let Some(b'0'..=b'9') = self.peek() {
            has_digits = true;
            self.pos += 1;
        }
        if !has_digits {
            return Err(GltfLoadError::InvalidJson(format!(
                "invalid number at offset {start}"
            )));
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let mut frac_digits = false;
            while let Some(b'0'..=b'9') = self.peek() {
                frac_digits = true;
                self.pos += 1;
            }
            if !frac_digits {
                return Err(GltfLoadError::InvalidJson(format!(
                    "invalid fractional number at offset {start}"
                )));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while let Some(b'0'..=b'9') = self.peek() {
                exp_digits = true;
                self.pos += 1;
            }
            if !exp_digits {
                return Err(GltfLoadError::InvalidJson(format!(
                    "invalid exponent at offset {start}"
                )));
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| GltfLoadError::InvalidJson(String::from("invalid UTF-8 in number")))?;
        let val: f64 = slice
            .parse()
            .map_err(|_| GltfLoadError::InvalidJson(format!("failed to parse number '{slice}'")))?;
        if !val.is_finite() {
            return Err(GltfLoadError::InvalidJson(format!(
                "non-finite number '{slice}'"
            )));
        }
        Ok(JsonValue::Number(val))
    }
}
