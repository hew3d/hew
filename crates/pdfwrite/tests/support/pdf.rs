//! A small, forgiving PDF reader for tests: indirect objects, decoded
//! streams, page content, and what the embedded-font checks need (Type0 fonts,
//! their `/W` arrays and decoded ToUnicode CMaps).
//!
//! It scans for `N G obj` at line starts, so it needs no xref table and reads
//! both Hew's output and Chromium's (Skia/PDF 1.4). It does not read object
//! streams, encryption or predictors; each fails loudly rather than guessing.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Name(String),
    Str(Vec<u8>),
    Array(Vec<Val>),
    Dict(Dict),
    Ref(u32),
}

pub type Dict = BTreeMap<String, Val>;

impl Val {
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Val::Name(n) => Some(n),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Val::Int(i) => Some(*i as f64),
            Val::Real(r) => Some(*r),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Val::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Val]> {
        match self {
            Val::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Val::Dict(d) => Some(d),
            _ => None,
        }
    }
    pub fn as_ref(&self) -> Option<u32> {
        match self {
            Val::Ref(r) => Some(*r),
            _ => None,
        }
    }
}

/// What `Pdf::image_xobjects` reads of one image.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageXObject {
    pub obj: u32,
    pub width: i64,
    pub height: i64,
    pub bits: i64,
    pub color_space: Option<String>,
    /// Object number of the `/SMask` image, when the image has one.
    pub smask: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Obj {
    pub val: Val,
    /// Raw (still encoded) stream bytes, when the object has a stream.
    pub stream: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Pdf {
    pub objs: BTreeMap<u32, Obj>,
    pub header: String,
}

// ---------------------------------------------------------------- parsing

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

fn is_ws(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}
fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> P<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() {
            if is_ws(self.b[self.i]) {
                self.i += 1;
            } else if self.b[self.i] == b'%' {
                while self.i < self.b.len() && !matches!(self.b[self.i], 10 | 13) {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }
    fn token(&mut self) -> &'a [u8] {
        let s = self.i;
        while self.i < self.b.len() && !is_ws(self.b[self.i]) && !is_delim(self.b[self.i]) {
            self.i += 1;
        }
        &self.b[s..self.i]
    }
    fn peek_int_ref(&mut self, first: i64) -> Option<Val> {
        // `first` was just read; look ahead for `G R`.
        let save = self.i;
        self.ws();
        let t = self.token();
        if !t.is_empty() && t.iter().all(u8::is_ascii_digit) {
            self.ws();
            if self.token() == b"R" {
                return Some(Val::Ref(first as u32));
            }
        }
        self.i = save;
        None
    }
    fn val(&mut self) -> Result<Val, String> {
        self.ws();
        let c = *self.b.get(self.i).ok_or("eof in value")?;
        match c {
            b'<' if self.b.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                let mut d = Dict::new();
                loop {
                    self.ws();
                    if self.b[self.i..].starts_with(b">>") {
                        self.i += 2;
                        return Ok(Val::Dict(d));
                    }
                    let k = match self.val()? {
                        Val::Name(n) => n,
                        o => return Err(format!("dict key not a name: {o:?}")),
                    };
                    let v = self.val()?;
                    d.insert(k, v);
                }
            }
            b'<' => {
                self.i += 1;
                let mut hex = Vec::new();
                while self.b[self.i] != b'>' {
                    if !is_ws(self.b[self.i]) {
                        hex.push(self.b[self.i]);
                    }
                    self.i += 1;
                }
                self.i += 1;
                if hex.len() % 2 == 1 {
                    hex.push(b'0');
                }
                Ok(Val::Str(
                    hex.chunks(2)
                        .map(|p| {
                            u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap_or(0)
                        })
                        .collect(),
                ))
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Ok(Val::Array(a));
                    }
                    a.push(self.val()?);
                }
            }
            b'(' => {
                self.i += 1;
                let mut depth = 1;
                let mut s = Vec::new();
                while depth > 0 {
                    let c = *self.b.get(self.i).ok_or("eof in string")?;
                    self.i += 1;
                    match c {
                        b'\\' => {
                            let e = self.b[self.i];
                            self.i += 1;
                            match e {
                                b'n' => s.push(10),
                                b'r' => s.push(13),
                                b't' => s.push(9),
                                b'b' => s.push(8),
                                b'f' => s.push(12),
                                b'0'..=b'7' => {
                                    let mut v = (e - b'0') as u32;
                                    for _ in 0..2 {
                                        match self.b.get(self.i) {
                                            Some(d @ b'0'..=b'7') => {
                                                v = v * 8 + (d - b'0') as u32;
                                                self.i += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    s.push(v as u8);
                                }
                                b'\r' => {
                                    if self.b.get(self.i) == Some(&b'\n') {
                                        self.i += 1;
                                    }
                                }
                                b'\n' => {}
                                o => s.push(o),
                            }
                        }
                        b'(' => {
                            depth += 1;
                            s.push(c);
                        }
                        b')' => {
                            depth -= 1;
                            if depth > 0 {
                                s.push(c);
                            }
                        }
                        _ => s.push(c),
                    }
                }
                Ok(Val::Str(s))
            }
            b'/' => {
                self.i += 1;
                let t = self.token();
                let mut name = String::new();
                let mut k = 0;
                while k < t.len() {
                    if t[k] == b'#' && k + 2 < t.len() {
                        let h = std::str::from_utf8(&t[k + 1..k + 3]).unwrap_or("");
                        if let Ok(v) = u8::from_str_radix(h, 16) {
                            name.push(v as char);
                            k += 3;
                            continue;
                        }
                    }
                    name.push(t[k] as char);
                    k += 1;
                }
                Ok(Val::Name(name))
            }
            _ => {
                let t = self.token();
                if t.is_empty() {
                    return Err(format!("unexpected byte {:?} at {}", c as char, self.i));
                }
                let s = std::str::from_utf8(t).map_err(|e| e.to_string())?;
                match s {
                    "true" => Ok(Val::Bool(true)),
                    "false" => Ok(Val::Bool(false)),
                    "null" => Ok(Val::Null),
                    _ => {
                        if let Ok(n) = s.parse::<i64>() {
                            if n >= 0
                                && let Some(r) = self.peek_int_ref(n)
                            {
                                return Ok(r);
                            }
                            Ok(Val::Int(n))
                        } else if let Ok(r) = s.parse::<f64>() {
                            Ok(Val::Real(r))
                        } else {
                            Err(format!("bad token {s:?}"))
                        }
                    }
                }
            }
        }
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

impl Pdf {
    pub fn parse(bytes: &[u8]) -> Result<Pdf, String> {
        if !bytes.starts_with(b"%PDF-") {
            return Err("no %PDF- header".into());
        }
        let header_end = bytes.iter().position(|&c| c == 10 || c == 13).unwrap_or(5);
        let header = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
        let mut objs = BTreeMap::new();
        let mut pos = 0usize;
        while pos < bytes.len() {
            let line_start = pos;
            // advance `pos` to the next line for the failure path
            let next_line = |from: usize| -> usize {
                let mut j = from;
                while j < bytes.len() && !matches!(bytes[j], 10 | 13) {
                    j += 1;
                }
                while j < bytes.len() && matches!(bytes[j], 10 | 13) {
                    j += 1;
                }
                j
            };
            let mut p = P {
                b: bytes,
                i: line_start,
            };
            let n = p.token();
            let ok = !n.is_empty() && n.iter().all(u8::is_ascii_digit) && {
                p.ws();
                let g = p.token();
                !g.is_empty() && g.iter().all(u8::is_ascii_digit) && {
                    p.ws();
                    p.token() == b"obj"
                }
            };
            if !ok {
                pos = next_line(line_start);
                continue;
            }
            let num: u32 = std::str::from_utf8(n).unwrap().parse().unwrap();
            let val = match p.val() {
                Ok(v) => v,
                Err(e) => return Err(format!("object {num}: {e}")),
            };
            p.ws();
            let mut stream = None;
            if bytes[p.i..].starts_with(b"stream") {
                let mut s = p.i + 6;
                if bytes.get(s) == Some(&13) {
                    s += 1;
                }
                if bytes.get(s) == Some(&10) {
                    s += 1;
                }
                let len = val
                    .as_dict()
                    .and_then(|d| d.get("Length"))
                    .and_then(Val::as_int)
                    .map(|l| l as usize);
                let end = match len {
                    Some(l)
                        if bytes[s..].len() >= l && {
                            let mut t = s + l;
                            while t < bytes.len() && is_ws(bytes[t]) {
                                t += 1;
                            }
                            bytes[t..].starts_with(b"endstream")
                        } =>
                    {
                        s + l
                    }
                    _ => {
                        let e = find(bytes, b"endstream", s)
                            .ok_or_else(|| format!("object {num}: no endstream"))?;
                        let mut e2 = e;
                        if e2 > s && bytes[e2 - 1] == 10 {
                            e2 -= 1;
                        }
                        if e2 > s && bytes[e2 - 1] == 13 {
                            e2 -= 1;
                        }
                        e2
                    }
                };
                stream = Some(bytes[s..end].to_vec());
                pos = find(bytes, b"endstream", end)
                    .map(|e| e + 9)
                    .unwrap_or(bytes.len());
            } else {
                pos = p.i;
            }
            objs.insert(num, Obj { val, stream });
        }
        if objs.is_empty() {
            return Err("no objects".into());
        }
        Ok(Pdf { objs, header })
    }

    pub fn obj(&self, n: u32) -> Option<&Obj> {
        self.objs.get(&n)
    }

    /// Follow references until a direct value.
    pub fn resolve<'a>(&'a self, v: &'a Val) -> &'a Val {
        let mut v = v;
        for _ in 0..32 {
            match v {
                Val::Ref(n) => match self.objs.get(n) {
                    Some(o) => v = &o.val,
                    None => return &Val::Null,
                },
                _ => return v,
            }
        }
        v
    }

    /// `dict[key]` with references followed.
    pub fn get<'a>(&'a self, d: &'a Dict, key: &str) -> Option<&'a Val> {
        d.get(key).map(|v| self.resolve(v))
    }

    pub fn dict_of(&self, n: u32) -> Option<&Dict> {
        self.objs.get(&n)?.val.as_dict()
    }

    /// The decoded stream of object `n` (FlateDecode, ASCIIHexDecode and
    /// no filter; any other filter returns the raw bytes unchanged only for
    /// DCTDecode, and an error otherwise).
    pub fn stream(&self, n: u32) -> Result<Vec<u8>, String> {
        let o = self.objs.get(&n).ok_or(format!("no object {n}"))?;
        let raw = o
            .stream
            .as_ref()
            .ok_or(format!("object {n} has no stream"))?;
        let d = o.val.as_dict().ok_or("stream object without dict")?;
        let filters: Vec<String> = match d.get("Filter").map(|f| self.resolve(f)) {
            None => vec![],
            Some(Val::Name(f)) => vec![f.clone()],
            Some(Val::Array(a)) => a
                .iter()
                .filter_map(|f| self.resolve(f).as_name().map(String::from))
                .collect(),
            Some(o) => return Err(format!("odd /Filter {o:?}")),
        };
        if d.contains_key("DecodeParms") {
            return Err(format!("object {n}: /DecodeParms not supported"));
        }
        let mut data = raw.clone();
        for f in filters {
            data = match f.as_str() {
                "FlateDecode" | "Fl" => miniz_oxide::inflate::decompress_to_vec_zlib(&data)
                    .map_err(|e| format!("object {n}: inflate: {e:?}"))?,
                "ASCIIHexDecode" => {
                    let hex: Vec<u8> = data
                        .iter()
                        .copied()
                        .take_while(|&c| c != b'>')
                        .filter(|c| !is_ws(*c))
                        .collect();
                    hex.chunks(2)
                        .map(|p| {
                            let s =
                                format!("{}{}", p[0] as char, *p.get(1).unwrap_or(&b'0') as char);
                            u8::from_str_radix(&s, 16).unwrap_or(0)
                        })
                        .collect()
                }
                "DCTDecode" => data,
                o => return Err(format!("object {n}: filter {o} not supported")),
            };
        }
        Ok(data)
    }

    // ---- pages

    /// Page dictionaries in document order, with their object numbers.
    pub fn pages(&self) -> Vec<(u32, &Dict)> {
        let root = self
            .objs
            .iter()
            .find(|(_, o)| {
                o.val
                    .as_dict()
                    .and_then(|d| d.get("Type"))
                    .and_then(Val::as_name)
                    == Some("Catalog")
            })
            .and_then(|(_, o)| o.val.as_dict());
        let mut out = Vec::new();
        if let Some(r) = root.and_then(|d| d.get("Pages")).and_then(Val::as_ref) {
            self.walk_pages(r, &mut out);
        }
        out
    }

    fn walk_pages<'a>(&'a self, n: u32, out: &mut Vec<(u32, &'a Dict)>) {
        let Some(d) = self.dict_of(n) else { return };
        match d.get("Type").and_then(Val::as_name) {
            Some("Pages") => {
                if let Some(Val::Array(kids)) = d.get("Kids").map(|k| self.resolve(k)) {
                    for k in kids {
                        if let Some(r) = k.as_ref() {
                            self.walk_pages(r, out);
                        }
                    }
                }
            }
            Some("Page") => out.push((n, d)),
            _ => {}
        }
    }

    /// A page's content streams, decoded and concatenated with newlines.
    pub fn page_content(&self, page: &Dict) -> Result<Vec<u8>, String> {
        let mut refs = Vec::new();
        match page.get("Contents") {
            Some(Val::Ref(r)) => match self.resolve(&Val::Ref(*r)) {
                Val::Array(a) => refs.extend(a.iter().filter_map(Val::as_ref)),
                _ => refs.push(*r),
            },
            Some(Val::Array(a)) => refs.extend(a.iter().filter_map(Val::as_ref)),
            _ => {}
        }
        let mut out = Vec::new();
        for r in refs {
            out.extend(self.stream(r)?);
            out.push(b'\n');
        }
        Ok(out)
    }

    // ---- image XObjects

    /// Every image XObject in the file, by object number: its sizes, color
    /// space, bit depth and the `/SMask` link, if any.
    pub fn image_xobjects(&self) -> Vec<ImageXObject> {
        let mut out = Vec::new();
        for (&n, o) in &self.objs {
            let Some(d) = o.val.as_dict() else { continue };
            if d.get("Subtype").and_then(Val::as_name) != Some("Image") {
                continue;
            }
            let int = |k: &str| self.get(d, k).and_then(Val::as_int);
            out.push(ImageXObject {
                obj: n,
                width: int("Width").unwrap_or(-1),
                height: int("Height").unwrap_or(-1),
                bits: int("BitsPerComponent").unwrap_or(-1),
                color_space: self
                    .get(d, "ColorSpace")
                    .and_then(Val::as_name)
                    .map(String::from),
                smask: d.get("SMask").and_then(Val::as_ref),
            });
        }
        out
    }

    // ---- fonts

    /// Every `/Type0` font in the file.
    pub fn type0_fonts(&self) -> Result<Vec<Type0Font>, String> {
        let mut out = Vec::new();
        for (&n, o) in &self.objs {
            let Some(d) = o.val.as_dict() else { continue };
            if d.get("Type").and_then(Val::as_name) != Some("Font")
                || d.get("Subtype").and_then(Val::as_name) != Some("Type0")
            {
                continue;
            }
            out.push(self.read_type0(n, d)?);
        }
        Ok(out)
    }

    /// Names of every simple (non-Type0) font, e.g. `Helvetica`.
    pub fn simple_font_names(&self) -> Vec<String> {
        self.objs
            .values()
            .filter_map(|o| o.val.as_dict())
            .filter(|d| {
                d.get("Type").and_then(Val::as_name) == Some("Font")
                    && d.get("Subtype").and_then(Val::as_name) != Some("Type0")
                    && d.get("Subtype").and_then(Val::as_name) != Some("CIDFontType2")
                    && d.get("Subtype").and_then(Val::as_name) != Some("CIDFontType0")
            })
            .filter_map(|d| d.get("BaseFont").and_then(Val::as_name).map(String::from))
            .collect()
    }

    fn read_type0(&self, n: u32, d: &Dict) -> Result<Type0Font, String> {
        let base_font = d
            .get("BaseFont")
            .and_then(Val::as_name)
            .unwrap_or("")
            .to_string();
        let encoding = self
            .get(d, "Encoding")
            .and_then(Val::as_name)
            .unwrap_or("")
            .to_string();
        let desc = match self.get(d, "DescendantFonts") {
            Some(Val::Array(a)) if a.len() == 1 => a[0].as_ref().ok_or("descendant not a ref")?,
            o => return Err(format!("font {n}: DescendantFonts {o:?}")),
        };
        let dd = self.dict_of(desc).ok_or("descendant missing")?;
        let cid_subtype = dd
            .get("Subtype")
            .and_then(Val::as_name)
            .unwrap_or("")
            .to_string();
        let cid_to_gid_identity =
            self.get(dd, "CIDToGIDMap").and_then(Val::as_name) == Some("Identity");
        // `/CIDToGIDMap` as a stream: two bytes per CID, big-endian gid.
        let cid_to_gid_obj = dd.get("CIDToGIDMap").and_then(Val::as_ref);
        let cid_to_gid = match cid_to_gid_obj {
            Some(r) if self.obj(r).is_some_and(|o| o.stream.is_some()) => {
                let raw = self.stream(r)?;
                if raw.len() % 2 != 0 {
                    return Err(format!("font {n}: odd-length CIDToGIDMap stream"));
                }
                Some(
                    raw.chunks(2)
                        .map(|p| u16::from_be_bytes([p[0], p[1]]))
                        .collect(),
                )
            }
            _ => None,
        };
        let default_width = self.get(dd, "DW").and_then(Val::as_f64);
        let widths = match self.get(dd, "W") {
            Some(Val::Array(w)) => parse_w(self, w)?,
            _ => BTreeMap::new(),
        };
        let font_file2 = match self
            .get(dd, "FontDescriptor")
            .and_then(Val::as_dict)
            .and_then(|fd| fd.get("FontFile2"))
            .and_then(Val::as_ref)
        {
            Some(r) => Some(self.stream(r)?),
            None => None,
        };
        let font_file3_ref = self
            .get(dd, "FontDescriptor")
            .and_then(Val::as_dict)
            .and_then(|fd| fd.get("FontFile3"))
            .and_then(Val::as_ref);
        let (font_file3, font_file3_subtype) = match font_file3_ref {
            Some(r) => (
                Some(self.stream(r)?),
                self.dict_of(r)
                    .and_then(|fd| fd.get("Subtype"))
                    .and_then(Val::as_name)
                    .map(String::from),
            ),
            None => (None, None),
        };
        let has_cid_to_gid_entry = dd.contains_key("CIDToGIDMap");
        let cid_system_info = self
            .get(dd, "CIDSystemInfo")
            .and_then(Val::as_dict)
            .map(|c| {
                let text = |k: &str| match self.get(c, k) {
                    Some(Val::Str(s)) => String::from_utf8_lossy(s).into_owned(),
                    _ => String::new(),
                };
                let supplement = self.get(c, "Supplement").and_then(Val::as_int);
                (text("Registry"), text("Ordering"), supplement.unwrap_or(-1))
            });
        let to_unicode_cmap = match d.get("ToUnicode").and_then(Val::as_ref) {
            Some(r) => Some(String::from_utf8_lossy(&self.stream(r)?).into_owned()),
            None => None,
        };
        let to_unicode = to_unicode_cmap
            .as_deref()
            .map(parse_cmap)
            .transpose()?
            .unwrap_or_default();
        Ok(Type0Font {
            obj: n,
            base_font,
            encoding,
            cid_subtype,
            cid_to_gid_identity,
            cid_to_gid_obj,
            cid_to_gid,
            default_width,
            widths,
            font_file2,
            font_file3,
            font_file3_subtype,
            has_cid_to_gid_entry,
            cid_system_info,
            to_unicode_cmap,
            to_unicode,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Type0Font {
    pub obj: u32,
    pub base_font: String,
    pub encoding: String,
    pub cid_subtype: String,
    pub cid_to_gid_identity: bool,
    /// Object number of the `/CIDToGIDMap` stream, when it is a stream.
    pub cid_to_gid_obj: Option<u32>,
    /// The decoded `/CIDToGIDMap` stream: index is the CID, value the gid
    /// in the embedded subset. `None` for `/Identity` or no map.
    pub cid_to_gid: Option<Vec<u16>>,
    pub default_width: Option<f64>,
    /// `/W`: CID to width in 1/1000 em.
    pub widths: BTreeMap<u32, f64>,
    /// The decoded `FontFile2` (a TrueType subset).
    pub font_file2: Option<Vec<u8>>,
    /// The decoded `FontFile3` (a bare CFF table), and its `/Subtype`.
    pub font_file3: Option<Vec<u8>>,
    pub font_file3_subtype: Option<String>,
    /// Whether the descendant font has a `/CIDToGIDMap` key at all.
    pub has_cid_to_gid_entry: bool,
    /// `/CIDSystemInfo`: registry, ordering, supplement.
    pub cid_system_info: Option<(String, String, i64)>,
    /// The decoded ToUnicode program, as text.
    pub to_unicode_cmap: Option<String>,
    /// ToUnicode: CID to the text it maps to.
    pub to_unicode: BTreeMap<u32, String>,
}

impl Type0Font {
    /// The subset glyph id a CID draws: through the `/CIDToGIDMap` stream,
    /// or the CID itself under `/Identity`. For `CIDFontType0`, through the
    /// CFF charset. `None` for a CID past the stream or not in the charset.
    pub fn gid(&self, cid: u32) -> Option<u32> {
        if self.cid_subtype == "CIDFontType0" {
            let cff = parse_cff(self.font_file3.as_deref()?).ok()?;
            let at = cff.charset.iter().position(|&c| u32::from(c) == cid)?;
            return Some(at as u32);
        }
        match &self.cid_to_gid {
            Some(m) => m.get(cid as usize).map(|&g| g as u32),
            None if self.cid_to_gid_identity => Some(cid),
            None => None,
        }
    }

    /// The width of a CID in 1/1000 em: its `/W` entry, else `/DW`, else
    /// the PDF default of 1000. (Chromium leaves out glyphs whose width
    /// equals `/DW`.)
    pub fn width(&self, cid: u32) -> f64 {
        self.widths
            .get(&cid)
            .copied()
            .or(self.default_width)
            .unwrap_or(1000.0)
    }
}

/// Parse a CIDFont `/W` array (both `c [w ...]` and `c1 c2 w` forms).
pub fn parse_w(pdf: &Pdf, w: &[Val]) -> Result<BTreeMap<u32, f64>, String> {
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < w.len() {
        let c = pdf.resolve(&w[i]).as_int().ok_or("W: cid not an integer")? as u32;
        match w.get(i + 1).map(|v| pdf.resolve(v)) {
            Some(Val::Array(ws)) => {
                for (k, x) in ws.iter().enumerate() {
                    out.insert(c + k as u32, pdf.resolve(x).as_f64().ok_or("W: width")?);
                }
                i += 2;
            }
            Some(v) => {
                let c2 = v.as_int().ok_or("W: range end")? as u32;
                let x = w
                    .get(i + 2)
                    .map(|v| pdf.resolve(v))
                    .and_then(Val::as_f64)
                    .ok_or("W: range width")?;
                for k in c..=c2 {
                    out.insert(k, x);
                }
                i += 3;
            }
            None => return Err("W: truncated".into()),
        }
    }
    Ok(out)
}

fn utf16be(hex: &[u8]) -> String {
    let units: Vec<u16> = hex
        .chunks(2)
        .map(|p| ((p[0] as u16) << 8) | *p.get(1).unwrap_or(&0) as u16)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Parse the `bfchar` and `bfrange` sections of a ToUnicode CMap into
/// code (CID) to text. Codes are read as big-endian integers of any width.
pub fn parse_cmap(text: &str) -> Result<BTreeMap<u32, String>, String> {
    let b = text.as_bytes();
    let mut out = BTreeMap::new();
    let mut p = P { b, i: 0 };
    let mut mode = 0; // 0 none, 1 bfchar, 2 bfrange
    let mut pending: Vec<Val> = Vec::new();
    loop {
        p.ws();
        if p.i >= b.len() {
            break;
        }
        let c = b[p.i];
        if matches!(c, b'<' | b'[' | b'/' | b'(') {
            let v = p.val()?;
            if mode != 0 && matches!(v, Val::Str(_) | Val::Array(_)) {
                pending.push(v);
                drain_cmap(mode, &mut pending, &mut out)?;
            }
            continue;
        }
        let t = p.token();
        if t.is_empty() {
            p.i += 1;
            continue;
        }
        match t {
            b"beginbfchar" => mode = 1,
            b"beginbfrange" => mode = 2,
            b"endbfchar" | b"endbfrange" => mode = 0,
            _ => {}
        }
        pending.clear();
    }
    Ok(out)
}

fn drain_cmap(
    mode: u8,
    pending: &mut Vec<Val>,
    out: &mut BTreeMap<u32, String>,
) -> Result<(), String> {
    if mode == 1 && pending.len() == 2 {
        let (Val::Str(s), Val::Str(d)) = (&pending[0], &pending[1]) else {
            return Err("bfchar entry".into());
        };
        out.insert(be_int(s), utf16be(d));
        pending.clear();
    } else if mode == 2 && pending.len() == 3 {
        match (&pending[0], &pending[1], &pending[2]) {
            (Val::Str(lo), Val::Str(hi), Val::Str(d)) => {
                let (lo, hi) = (be_int(lo), be_int(hi));
                let mut units: Vec<u16> = d
                    .chunks(2)
                    .map(|p| ((p[0] as u16) << 8) | *p.get(1).unwrap_or(&0) as u16)
                    .collect();
                for k in 0..=hi.saturating_sub(lo) {
                    out.insert(lo + k, String::from_utf16_lossy(&units));
                    if let Some(last) = units.last_mut() {
                        *last = last.wrapping_add(1);
                    }
                }
            }
            (Val::Str(lo), Val::Str(_), Val::Array(ds)) => {
                let lo = be_int(lo);
                for (k, d) in ds.iter().enumerate() {
                    if let Val::Str(d) = d {
                        out.insert(lo + k as u32, utf16be(d));
                    }
                }
            }
            _ => return Err("bfrange entry".into()),
        }
        pending.clear();
    }
    Ok(())
}

fn be_int(s: &[u8]) -> u32 {
    s.iter().fold(0u32, |a, &c| (a << 8) | c as u32)
}

// ------------------------------------------------- mark blocks (decision 14)
//
// Contract with the writer (docs/design/pdf-fonts.md decision 14, design
// answers 4). A mark is a shaped glyph with no text of its own. It is not in
// the text object. After the item's `ET` the content holds one block per item
// that has marks:
//
//   q <gray> g a b c d e f cm
//     q 1 0 0 1 X Y cm  m/l/c/h ...  f  Q      (one per mark, emitted order)
//   Q
//
// `a b c d e f` is the item's text matrix times size over units-per-em, so
// X and Y are font units. A block that does not open with `q <gray> g` and a
// `cm` is not a mark block (an image or a rectangle may follow an item).

/// A path operator, operands as written.
#[derive(Debug, Clone, PartialEq)]
pub enum PathOp {
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
    Close,
}

/// One mark: its own `cm`, its path and its fill operator.
#[derive(Debug, Clone, Default)]
pub struct Mark {
    pub cm: [f64; 6],
    pub ops: Vec<PathOp>,
    /// `f` (nonzero) or whatever the writer used.
    pub fill: String,
    /// Operators the contract does not allow inside a mark.
    pub stray: Vec<String>,
}

impl Mark {
    pub fn translate(&self) -> (f64, f64) {
        (self.cm[4], self.cm[5])
    }
    /// Whether the mark's `cm` is a pure translation.
    pub fn is_translation(&self) -> bool {
        self.cm[..4] == [1.0, 0.0, 0.0, 1.0]
    }
    /// Min and max of every point of the path (control points included).
    pub fn bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        let mut pts: Vec<[f64; 2]> = Vec::new();
        for op in &self.ops {
            match op {
                PathOp::Move(x, y) | PathOp::Line(x, y) => pts.push([*x, *y]),
                PathOp::Curve(c) => {
                    pts.extend([[c[0], c[1]], [c[2], c[3]], [c[4], c[5]]]);
                }
                PathOp::Close => {}
            }
        }
        let first = *pts.first()?;
        Some(pts.iter().fold((first, first), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        }))
    }
}

/// The block after one item's `ET`.
#[derive(Debug, Clone, Default)]
pub struct MarkBlock {
    pub gray: f64,
    /// The outer `cm`.
    pub cm: [f64; 6],
    pub marks: Vec<Mark>,
    /// Operators the contract does not allow between the marks.
    pub stray: Vec<String>,
}

/// One `BT` ... `ET` item of a content stream, and its mark block, if any.
#[derive(Debug, Clone)]
pub struct ContentItem {
    /// The last `Tf` size, in points.
    pub size: f64,
    /// The text matrix at the first show (`Td` or `Tm`).
    pub text_matrix: [f64; 6],
    /// Every string shown, with the font resource it was shown in.
    pub shown: Vec<(String, Vec<u8>)>,
    pub block: Option<MarkBlock>,
}

impl ContentItem {
    pub fn marks(&self) -> &[Mark] {
        self.block.as_ref().map_or(&[], |b| &b.marks)
    }
    /// The outer `cm` the contract asks for: text matrix times size over
    /// units-per-em.
    pub fn expected_block_cm(&self, upem: f64) -> [f64; 6] {
        let k = self.size / upem;
        let t = self.text_matrix;
        [t[0] * k, t[1] * k, t[2] * k, t[3] * k, t[4], t[5]]
    }
}

#[derive(Debug, Clone)]
enum CTok {
    Num(f64),
    Name(String),
    Str(Vec<u8>),
    Op(String),
}

fn lex_content(b: &[u8]) -> Vec<CTok> {
    let mut out = Vec::new();
    let mut i = 0;
    let stop = |c: u8| is_ws(c) || is_delim(c);
    while i < b.len() {
        let c = b[i];
        if is_ws(c) || matches!(c, b'[' | b']') {
            i += 1;
        } else if c == b'%' {
            while i < b.len() && !matches!(b[i], 10 | 13) {
                i += 1;
            }
        } else if c == b'/' {
            let s = i + 1;
            i += 1;
            while i < b.len() && !stop(b[i]) {
                i += 1;
            }
            out.push(CTok::Name(String::from_utf8_lossy(&b[s..i]).into()));
        } else if c == b'<' {
            let s = i + 1;
            while i < b.len() && b[i] != b'>' {
                i += 1;
            }
            let hex: Vec<u8> = b[s..i.min(b.len())]
                .iter()
                .copied()
                .filter(|c| !is_ws(*c))
                .collect();
            i += 1;
            out.push(CTok::Str(
                hex.chunks(2)
                    .map(|p| {
                        let t = format!("{}{}", p[0] as char, *p.get(1).unwrap_or(&b'0') as char);
                        u8::from_str_radix(&t, 16).unwrap_or(0)
                    })
                    .collect(),
            ));
        } else if c == b'(' {
            i += 1;
            let mut depth = 1;
            let mut v = Vec::new();
            while i < b.len() {
                let ch = b[i];
                i += 1;
                match ch {
                    b'\\' if i < b.len() => {
                        v.push(b[i]);
                        i += 1;
                    }
                    b'(' => {
                        depth += 1;
                        v.push(ch);
                    }
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        v.push(ch);
                    }
                    _ => v.push(ch),
                }
            }
            out.push(CTok::Str(v));
        } else {
            let s = i;
            while i < b.len() && !stop(b[i]) {
                i += 1;
            }
            if i == s {
                i += 1; // a stray delimiter
                continue;
            }
            let w = String::from_utf8_lossy(&b[s..i]).into_owned();
            match w.parse::<f64>() {
                Ok(n) => out.push(CTok::Num(n)),
                Err(_) => out.push(CTok::Op(w)),
            }
        }
    }
    out
}

struct BlockState {
    depth: u32,
    first: bool,
    has_cm: bool,
    block: MarkBlock,
    mark: Option<Mark>,
}

/// Read every `BT` ... `ET` item of a decoded content stream and the mark
/// block that follows it, if the item has one.
pub fn content_items(content: &[u8]) -> Vec<ContentItem> {
    let mut items: Vec<ContentItem> = Vec::new();
    let mut cur: Option<ContentItem> = None;
    let mut font = String::new();
    let mut stack: Vec<CTok> = Vec::new();
    let mut after_et = false;
    let mut blk: Option<BlockState> = None;
    for t in lex_content(content) {
        let CTok::Op(op) = t else {
            stack.push(t);
            continue;
        };
        let nums: Vec<f64> = stack
            .iter()
            .filter_map(|t| if let CTok::Num(n) = t { Some(*n) } else { None })
            .collect();
        let six = |n: &[f64]| -> [f64; 6] {
            let mut a = [0.0; 6];
            for (d, s) in a.iter_mut().zip(n.iter().rev().take(6).rev()) {
                *d = *s;
            }
            a
        };
        if let Some(item) = cur.as_mut() {
            match op.as_str() {
                "ET" => {
                    items.extend(cur.take());
                    after_et = true;
                    stack.clear();
                    continue;
                }
                "Tf" => {
                    item.size = nums.last().copied().unwrap_or(0.0);
                    if let Some(CTok::Name(n)) =
                        stack.iter().rev().find(|t| matches!(t, CTok::Name(_)))
                    {
                        font = n.clone();
                    }
                }
                "Td" if nums.len() >= 2 => {
                    item.text_matrix[4] += nums[nums.len() - 2];
                    item.text_matrix[5] += nums[nums.len() - 1];
                }
                "Tm" => item.text_matrix = six(&nums),
                "Tj" | "TJ" => {
                    for t in &stack {
                        if let CTok::Str(s) = t {
                            item.shown.push((font.clone(), s.clone()));
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(b) = blk.as_mut() {
            let mut abort = false;
            if b.first {
                if op == "g" {
                    b.block.gray = nums.last().copied().unwrap_or(0.0);
                    b.first = false;
                } else {
                    abort = true;
                }
            } else {
                match op.as_str() {
                    "cm" if b.depth == 1 && !b.has_cm => {
                        b.block.cm = six(&nums);
                        b.has_cm = true;
                    }
                    "cm" if b.depth == 2 => {
                        if let Some(m) = b.mark.as_mut() {
                            m.cm = six(&nums);
                        }
                    }
                    "q" if b.has_cm => {
                        b.depth += 1;
                        if b.depth == 2 {
                            b.mark = Some(Mark::default());
                        } else if let Some(m) = b.mark.as_mut() {
                            m.stray.push("q".into());
                        }
                    }
                    "Q" if b.has_cm => {
                        if b.depth == 2 {
                            b.block.marks.extend(b.mark.take());
                        }
                        b.depth -= 1;
                        if b.depth == 0 {
                            let done = std::mem::take(&mut b.block);
                            if let Some(last) = items.last_mut() {
                                last.block = Some(done);
                            }
                            blk = None;
                            after_et = false;
                            stack.clear();
                            continue;
                        }
                    }
                    "m" | "l" | "c" | "h" | "f" | "f*" if b.mark.is_some() => {
                        let m = b.mark.as_mut().unwrap();
                        let n =
                            |k: usize| nums.get(nums.len().wrapping_sub(k)).copied().unwrap_or(0.0);
                        match op.as_str() {
                            "m" => m.ops.push(PathOp::Move(n(2), n(1))),
                            "l" => m.ops.push(PathOp::Line(n(2), n(1))),
                            "c" => m.ops.push(PathOp::Curve(six(&nums))),
                            "h" => m.ops.push(PathOp::Close),
                            _ => m.fill = op.clone(),
                        }
                    }
                    _ if !b.has_cm => abort = true,
                    _ => match b.mark.as_mut() {
                        Some(m) => m.stray.push(op.clone()),
                        None => b.block.stray.push(op.clone()),
                    },
                }
            }
            if abort {
                blk = None;
                after_et = false;
            }
        } else if op == "q" && after_et {
            blk = Some(BlockState {
                depth: 1,
                first: true,
                has_cm: false,
                block: MarkBlock::default(),
                mark: None,
            });
            after_et = false;
        } else if op == "BT" {
            cur = Some(ContentItem {
                size: 0.0,
                text_matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                shown: Vec::new(),
                block: None,
            });
            after_et = false;
        } else {
            after_et = false;
        }
        stack.clear();
    }
    items
}

// ------------------------------------------------------- glyf, from bytes

/// A table's (offset, length) in a TrueType file, bounds-checked.
pub fn sfnt_table(font: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let u16at = |o: usize| {
        font.get(o..o + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]) as usize)
    };
    let u32at = |o: usize| {
        font.get(o..o + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    for i in 0..u16at(4)? {
        let r = 12 + i * 16;
        if font.get(r..r + 4)? == tag {
            return Some((u32at(r + 8)?, u32at(r + 12)?));
        }
    }
    None
}

/// The absolute byte range of glyph `gid`'s entry in `glyf`.
pub fn glyf_range(font: &[u8], gid: u32) -> Option<(usize, usize)> {
    let (head, _) = sfnt_table(font, b"head")?;
    let (loca, loca_len) = sfnt_table(font, b"loca")?;
    let (glyf, glyf_len) = sfnt_table(font, b"glyf")?;
    let long = u16::from_be_bytes([*font.get(head + 50)?, *font.get(head + 51)?]) != 0;
    let (entry, count) = if long {
        (4, loca_len / 4)
    } else {
        (2, loca_len / 2)
    };
    let gid = gid as usize;
    if gid + 1 >= count {
        return None;
    }
    let at = |i: usize| -> Option<usize> {
        let o = loca + i * entry;
        Some(if long {
            u32::from_be_bytes(font.get(o..o + 4)?.try_into().ok()?) as usize
        } else {
            2 * u16::from_be_bytes(font.get(o..o + 2)?.try_into().ok()?) as usize
        })
    };
    let (a, b) = (at(gid)?, at(gid + 1)?);
    (a <= b && b <= glyf_len).then_some((glyf + a, glyf + b))
}

/// Whether glyph `gid` has no outline (an empty entry or no contours).
pub fn glyph_is_empty(font: &[u8], gid: u32) -> bool {
    match glyf_range(font, gid) {
        Some((a, b)) => b - a < 10 || i16::from_be_bytes([font[a], font[a + 1]]) == 0,
        None => true,
    }
}

/// The bounding box `[xMin, yMin, xMax, yMax]` in a glyph's `glyf` header.
pub fn glyph_header_bbox(font: &[u8], gid: u32) -> Option<[i16; 4]> {
    let (a, b) = glyf_range(font, gid)?;
    if b - a < 10 {
        return None;
    }
    let r = |k: usize| i16::from_be_bytes([font[a + 2 + 2 * k], font[a + 3 + 2 * k]]);
    Some([r(0), r(1), r(2), r(3)])
}

impl Pdf {
    /// Resource name to Type0 font, for one page.
    pub fn font_resources(&self, page: &Dict) -> BTreeMap<String, Type0Font> {
        let all = self.type0_fonts().unwrap();
        let mut out = BTreeMap::new();
        let Some(res) = self.get(page, "Resources").and_then(Val::as_dict) else {
            return out;
        };
        let Some(fonts) = self.get(res, "Font").and_then(Val::as_dict) else {
            return out;
        };
        for (name, v) in fonts {
            if let Some(f) = v.as_ref().and_then(|r| all.iter().find(|f| f.obj == r)) {
                out.insert(name.clone(), f.clone());
            }
        }
        out
    }

    /// How many glyphs of an item's text are CIDs with no ToUnicode entry
    /// (a mark written as a text glyph). Built-in fonts are not counted.
    pub fn textless_cids(&self, page: &Dict, item: &ContentItem) -> usize {
        let fonts = self.font_resources(page);
        item.shown
            .iter()
            .filter_map(|(res, bytes)| fonts.get(res).map(|f| (f, bytes)))
            .flat_map(|(f, bytes)| {
                bytes
                    .chunks(2)
                    .map(|p| u16::from_be_bytes([p[0], *p.get(1).unwrap_or(&0)]) as u32)
                    .filter(|c| !f.to_unicode.contains_key(c))
                    .collect::<Vec<_>>()
            })
            .count()
    }
}

// -------------------------------------------------------------- CFF, bare

/// What the checks need of a bare `CFF ` table.
#[derive(Debug, Clone)]
pub struct Cff {
    /// The Top DICT opens with `ROS`: a CID-keyed font.
    pub cid_keyed: bool,
    pub num_glyphs: usize,
    /// Glyph id to CID (CID-keyed fonts).
    pub charset: Vec<u16>,
    /// Each glyph's charstring.
    pub charstrings: Vec<Vec<u8>>,
}

fn cff_u(d: &[u8], o: usize, n: usize) -> Result<usize, String> {
    let b = d.get(o..o + n).ok_or("CFF: truncated")?;
    Ok(b.iter().fold(0usize, |a, &c| (a << 8) | c as usize))
}

/// An INDEX at `o`: its entries and the offset just past it.
fn cff_index(d: &[u8], o: usize) -> Result<(Vec<&[u8]>, usize), String> {
    let count = cff_u(d, o, 2)?;
    if count == 0 {
        return Ok((Vec::new(), o + 2));
    }
    let size = cff_u(d, o + 2, 1)?;
    let base = o + 3 + (count + 1) * size - 1;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let a = cff_u(d, o + 3 + i * size, size)?;
        let b = cff_u(d, o + 3 + (i + 1) * size, size)?;
        out.push(d.get(base + a..base + b).ok_or("CFF: INDEX entry")?);
    }
    let end = base + cff_u(d, o + 3 + count * size, size)?;
    Ok((out, end))
}

/// Top DICT: operator (12 x is 1200 + x) to its integer operands.
fn cff_dict(d: &[u8]) -> Result<BTreeMap<u32, Vec<i64>>, String> {
    let mut out = BTreeMap::new();
    let mut args = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let b = d[i] as i64;
        match d[i] {
            0..=21 => {
                let mut op = u32::from(d[i]);
                if op == 12 {
                    i += 1;
                    op = 1200 + cff_u(d, i, 1)? as u32;
                }
                out.insert(op, std::mem::take(&mut args));
                i += 1;
            }
            28 => {
                args.push(cff_u(d, i + 1, 2)? as u16 as i16 as i64);
                i += 3;
            }
            29 => {
                args.push(cff_u(d, i + 1, 4)? as u32 as i32 as i64);
                i += 5;
            }
            30 => {
                // A real number: skip its nibbles.
                i += 1;
                while i < d.len() && d[i] & 0x0F != 0x0F && d[i] >> 4 != 0x0F {
                    i += 1;
                }
                i += 1;
                args.push(0);
            }
            32..=246 => {
                args.push(b - 139);
                i += 1;
            }
            247..=250 => {
                args.push((b - 247) * 256 + cff_u(d, i + 1, 1)? as i64 + 108);
                i += 2;
            }
            251..=254 => {
                args.push(-(b - 251) * 256 - cff_u(d, i + 1, 1)? as i64 - 108);
                i += 2;
            }
            _ => return Err("CFF: DICT byte".into()),
        }
    }
    Ok(out)
}

/// Read a bare CFF table (not an OpenType wrapper around one).
pub fn parse_cff(d: &[u8]) -> Result<Cff, String> {
    if d.first() != Some(&1) {
        return Err("CFF: not a bare CFF version 1 table".into());
    }
    let header = cff_u(d, 2, 1)?;
    let (_names, at) = cff_index(d, header)?;
    let (tops, _) = cff_index(d, at)?;
    let top = cff_dict(tops.first().ok_or("CFF: no Top DICT")?)?;
    let arg = |op: u32| top.get(&op).and_then(|a| a.first()).map(|&v| v as usize);
    let (strings, _) = cff_index(d, arg(17).ok_or("CFF: no CharStrings")?)?;
    let num_glyphs = strings.len();
    let cid_keyed = top.contains_key(&1230);
    let mut charset = vec![0u16];
    let at = arg(15).unwrap_or(0);
    if at > 2 {
        let format = cff_u(d, at, 1)?;
        let mut p = at + 1;
        while charset.len() < num_glyphs {
            if format == 0 {
                charset.push(cff_u(d, p, 2)? as u16);
                p += 2;
            } else {
                let first = cff_u(d, p, 2)?;
                let n = if format == 1 { 1 } else { 2 };
                let left = cff_u(d, p + 2, n)?;
                p += 2 + n;
                for k in 0..=left {
                    charset.push((first + k) as u16);
                }
            }
        }
    }
    Ok(Cff {
        cid_keyed,
        num_glyphs,
        charset,
        charstrings: strings.iter().map(|s| s.to_vec()).collect(),
    })
}
