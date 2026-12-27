//! Types shared by the prototype host, renderer and Python binding.
//!
//! These types describe files and pages. They hold no numerical method:
//! SpecKit supplies every spectral array and the plan digest.

pub mod layout;
pub mod session;

use std::collections::BTreeMap;

/// Named float64 arrays returned by the engine, all in SpecKit's units.
///
/// The engine supplies `f`, `asd`, `asd_dev`, `asd_emp_dev`, `nu` and `K`.
/// It also supplies `band_lower` and `band_upper` (`asd -/+ sigma * width`)
/// and `one_average` (1.0 where `K` is 1, otherwise 0.0). The host and the
/// renderer read these arrays and never derive them. `NaN` means unavailable.
pub type Arrays = BTreeMap<String, Vec<f64>>;
