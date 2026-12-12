use std::collections::HashMap;

/// Identifies a source file within a [`SourceMap`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileId(pub u32);

/// A byte-offset range `[start, end)` in a specific source file.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(file: FileId, start: u32, end: u32) -> Self {
        Self { file, start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        debug_assert_eq!(self.file, other.file);
        Span {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// A single loaded source file with precomputed line-start byte offsets.
#[derive(Debug)]
pub struct SourceFile {
    pub id: FileId,
    pub name: String,
    pub source: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    pub fn new(id: FileId, name: String, source: String) -> Self {
        let mut line_starts = vec![0u32];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push((idx + 1) as u32);
            }
        }
        Self {
            id,
            name,
            source,
            line_starts,
        }
    }

    /// Returns 1-based `(line, column)` for a byte offset.
    pub fn line_col(&self, offset: u32) -> (usize, usize) {
        let clamped = (offset as usize).min(self.source.len());
        let line_idx = match self.line_starts.binary_search(&(clamped as u32)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx] as usize;
        let col = self.source[line_start..clamped].chars().count() + 1;
        (line_idx + 1, col)
    }

    /// Returns the text of the 1-based line number (without trailing `\r` or `\n`).
    pub fn line_text(&self, line_1_based: usize) -> &str {
        if line_1_based == 0 || line_1_based > self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[line_1_based - 1] as usize;
        let end = if line_1_based < self.line_starts.len() {
            self.line_starts[line_1_based] as usize
        } else {
            self.source.len()
        };
        self.source[start..end].trim_end_matches(['\r', '\n'])
    }
}

/// Stores all loaded source files for diagnostics and span resolution.
#[derive(Debug, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(&mut self, name: impl Into<String>, source: impl Into<String>) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files
            .push(SourceFile::new(id, name.into(), source.into()));
        id
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id.0 as usize]
    }
}

/// An interned identifier or string symbol.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Symbol(pub u32);

/// Interns strings so identifier comparisons are O(1) integer equality.
#[derive(Debug, Default)]
pub struct StringInterner {
    map: HashMap<String, Symbol>,
    strings: Vec<String>,
}

impl StringInterner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, s: &str) -> Symbol {
        if let Some(&sym) = self.map.get(s) {
            return sym;
        }
        let sym = Symbol(self.strings.len() as u32);
        let owned = s.to_owned();
        self.strings.push(owned.clone());
        self.map.insert(owned, sym);
        sym
    }

    pub fn resolve(&self, sym: Symbol) -> &str {
        &self.strings[sym.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_mapping() {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", "first\nsecond\nthird");
        let file = sm.get(fid);
        assert_eq!(file.line_col(0), (1, 1));
        assert_eq!(file.line_col(5), (1, 6));
        assert_eq!(file.line_col(6), (2, 1));
        assert_eq!(file.line_col(8), (2, 3));
        assert_eq!(file.line_text(2), "second");
        assert_eq!(file.line_text(3), "third");
    }

    #[test]
    fn interner_deduplicates() {
        let mut interner = StringInterner::new();
        let a = interner.intern("factorial");
        let b = interner.intern("factorial");
        let c = interner.intern("main");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(interner.resolve(a), "factorial");
    }
}
