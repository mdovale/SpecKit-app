//! Python binding for one host document and the shared renderer.
//!
//! Commands and replies travel as JSON. Arrays travel as bytes. SpecKit
//! estimates every spectrum, width and plan digest. This crate stores and
//! draws values the host already holds.

use std::sync::Mutex;

use ::speckit_host::document::Document as HostDocument;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};
use speckit_format::Arrays;
use speckit_format::layout::FigureLayout;
use speckit_render::{
    DEFAULT_FONT, DEFAULT_FONT_SHA256, FontBytes, render as render_page, to_pdf, to_png, to_svg,
};

pyo3::create_exception!(speckit_host, HostError, PyException);

fn host_err(message: impl ToString) -> PyErr {
    HostError::new_err(message.to_string())
}

fn f64_from_le(bytes: &[u8]) -> PyResult<Vec<f64>> {
    if !bytes.len().is_multiple_of(8) {
        return Err(host_err("float64 byte length must be a multiple of 8"));
    }
    let mut values = Vec::with_capacity(bytes.len() / 8);
    for chunk in bytes.as_chunks::<8>().0 {
        values.push(f64::from_le_bytes(*chunk));
    }
    Ok(values)
}

fn arrays_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<Arrays> {
    let mut arrays = Arrays::new();
    for (key, value) in dict.iter() {
        let name: String = key.extract()?;
        let bytes: Vec<u8> = value.extract()?;
        arrays.insert(name, f64_from_le(&bytes)?);
    }
    Ok(arrays)
}

fn metadata_from_list(list: &Bound<'_, PyList>) -> PyResult<Vec<(String, String)>> {
    let mut metadata = Vec::with_capacity(list.len());
    for item in list.iter() {
        let pair: (String, String) = item.extract()?;
        metadata.push(pair);
    }
    Ok(metadata)
}

fn fonts_for_layout(layout: &FigureLayout) -> PyResult<FontBytes> {
    let mut fonts = FontBytes::new();
    for font in &layout.fonts {
        if font.id.is_empty() {
            return Err(host_err("layout font id must not be empty"));
        }
        if !font.sha256.eq_ignore_ascii_case(DEFAULT_FONT_SHA256) {
            return Err(host_err(format!(
                "layout font '{}' SHA-256 is {}, expected {}",
                font.id, font.sha256, DEFAULT_FONT_SHA256
            )));
        }
        fonts.insert(font.id.clone(), DEFAULT_FONT.to_vec());
    }
    Ok(fonts)
}

/// One open session. Commands follow `docs/reference/host-contract.md`.
#[pyclass]
struct Document {
    inner: Mutex<HostDocument>,
}

#[pymethods]
impl Document {
    /// Create a document. ``max_decoded_values`` of ``None`` means no limit.
    #[new]
    #[pyo3(signature = (max_decoded_values=None))]
    fn new(max_decoded_values: Option<u64>) -> Self {
        Self {
            inner: Mutex::new(HostDocument::new(max_decoded_values)),
        }
    }

    /// Run one JSON command with its binary payload.
    ///
    /// The GIL is released for the host call. Returns ``(json, payload)``.
    #[pyo3(signature = (json, payload=None))]
    fn call<'py>(
        &self,
        py: Python<'py>,
        json: &str,
        payload: Option<&[u8]>,
    ) -> PyResult<(String, Bound<'py, PyBytes>)> {
        let command = json.to_owned();
        let bytes = payload.unwrap_or(&[]).to_vec();
        let result = py.detach(|| {
            let mut document = self
                .inner
                .lock()
                .map_err(|_| "the document lock was poisoned".to_string())?;
            Ok::<_, String>(document.call(&command, &bytes))
        });
        let result = result.map_err(host_err)?;
        Ok((result.json, PyBytes::new(py, &result.payload)))
    }
}

/// Draw one page with the default font after checking each layout font.
///
/// ``format`` is ``png``, ``svg`` or ``pdf``. ``scale`` is pixels per point
/// for PNG and is ignored for the other formats.
#[pyfunction]
#[pyo3(signature = (layout_json, arrays, metadata, format, scale))]
fn render<'py>(
    py: Python<'py>,
    layout_json: &str,
    arrays: &Bound<'_, PyDict>,
    metadata: &Bound<'_, PyList>,
    format: &str,
    scale: f64,
) -> PyResult<Bound<'py, PyBytes>> {
    let layout: FigureLayout = serde_json::from_str(layout_json).map_err(host_err)?;
    let arrays = arrays_from_dict(arrays)?;
    let fonts = fonts_for_layout(&layout)?;
    let metadata = metadata_from_list(metadata)?;
    let page = render_page(&layout, &arrays, &fonts, &metadata).map_err(host_err)?;
    let bytes = match format {
        "png" => to_png(&page, scale).map_err(host_err)?,
        "svg" => to_svg(&page).map_err(host_err)?.into_bytes(),
        "pdf" => to_pdf(&page).map_err(host_err)?,
        other => {
            return Err(host_err(format!(
                "format must be 'png', 'svg' or 'pdf', got '{other}'"
            )));
        }
    };
    Ok(PyBytes::new(py, &bytes))
}

#[pymodule]
fn speckit_host(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("HostError", m.py().get_type::<HostError>())?;
    m.add_class::<Document>()?;
    m.add_function(wrap_pyfunction!(render, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::f64_from_le;

    #[test]
    fn float64_bytes_keep_signed_zero_and_nan_bits() {
        let values = [
            1.0,
            -0.0,
            f64::from_bits(0x3ff0_0000_0000_0001),
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_0001),
        ];
        let mut bytes = Vec::new();
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let back = f64_from_le(&bytes).expect("length is a multiple of 8");
        for (left, right) in values.iter().zip(back.iter()) {
            assert_eq!(left.to_bits(), right.to_bits());
        }
    }
}
