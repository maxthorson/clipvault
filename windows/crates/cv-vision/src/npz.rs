//! Reads the reference files that ship with the engine (float16, float32, uint8 and text arrays).

use std::io::{Cursor, Read};

use cv_core::{EngineError, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    /// float16 arrays are widened.
    F32(Vec<f32>),
    U8(Vec<u8>),
    Text(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Array {
    pub name: String,
    pub shape: Vec<usize>,
    pub data: Data,
}

impl Array {
    pub fn floats(&self) -> &[f32] {
        if let Data::F32(v) = &self.data { v } else { &[] }
    }

    pub fn bytes(&self) -> &[u8] {
        if let Data::U8(v) = &self.data { v } else { &[] }
    }

    pub fn text(&self) -> &[String] {
        if let Data::Text(v) = &self.data { v } else { &[] }
    }
}

/// The arrays in file order, which decides ties between reference maps.
pub fn read(file: &[u8]) -> Result<Vec<Array>> {
    let broken = |what: String| EngineError::value(format!("reference file is damaged: {what}"));
    let mut zip = zip::ZipArchive::new(Cursor::new(file)).map_err(|e| broken(e.to_string()))?;
    (0..zip.len())
        .map(|i| {
            let mut entry = zip.by_index(i).map_err(|e| broken(e.to_string()))?;
            let name = entry.name().trim_end_matches(".npy").to_string();
            let mut raw = vec![];
            entry.read_to_end(&mut raw)?;
            let (shape, data) = array(&raw).ok_or_else(|| broken(name.clone()))?;
            Ok(Array { name, shape, data })
        })
        .collect()
}

pub fn find<'a>(arrays: &'a [Array], name: &str) -> Result<&'a Array> {
    arrays.iter().find(|a| a.name == name).ok_or_else(|| EngineError::key(name))
}

fn array(raw: &[u8]) -> Option<(Vec<usize>, Data)> {
    let raw = raw.strip_prefix(b"\x93NUMPY")?;
    let (start, length) = match raw.first()? {
        1 => (4, u16::from_le_bytes(raw.get(2..4)?.try_into().ok()?) as usize),
        _ => (6, u32::from_le_bytes(raw.get(2..6)?.try_into().ok()?) as usize),
    };
    let head = std::str::from_utf8(raw.get(start..start + length)?).ok()?;
    let after = |key: &str| head.split_once(key).map(|(_, rest)| rest);
    let by_column = head.contains("'fortran_order': True");
    let kind = after("'descr': '")?.split('\'').next()?;
    let shape: Vec<usize> =
        after("'shape': (")?.split(')').next()?.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let body = &raw[start + length..];
    let floats = |values| if by_column { by_row(values, &shape) } else { Some(values) };
    let data = match kind {
        "<f4" => Data::F32(floats(body.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect())?),
        "<f2" => Data::F32(floats(body.as_chunks().0.iter().map(|b| half::f16::from_le_bytes(*b).to_f32()).collect())?),
        _ if by_column => return None,
        "|u1" => Data::U8(body.to_vec()),
        _ => {
            let width: usize = kind.strip_prefix("<U")?.parse().ok()?;
            let letter = |b: &[u8; 4]| char::from_u32(u32::from_le_bytes(*b));
            Data::Text(
                body.chunks_exact(width * 4)
                    .map(|item| item.as_chunks().0.iter().filter_map(letter).take_while(|c| *c != '\0').collect())
                    .collect(),
            )
        }
    };
    Some((shape, data))
}

/// The usual order of a table that was stored column by column.
fn by_row(values: Vec<f32>, shape: &[usize]) -> Option<Vec<f32>> {
    let &[rows, columns] = shape else { return None };
    if values.len() != rows * columns {
        return None;
    }
    Some((0..rows).flat_map(|row| values.iter().skip(row).step_by(rows).copied()).collect())
}
