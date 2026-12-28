# Host contract

One Rust type, `Document` in `crates/host`, holds an open session. The
macOS app, the Windows app, the Web page and Python all drive it with the
same commands. A front end collects input, passes bytes between the host
and the engine, and draws what comes back. It does not keep a second copy
of the workflow.

SpecKit computes every spectral array, both uncertainty widths and the
plan digest. The host stores, checks and draws those arrays.

## One call

```text
call(command JSON, payload bytes) -> (reply JSON, payload bytes)
```

- C: `speckit_document_call` in `crates/capi/include/speckit_host.h`.
- WebAssembly: `HostDocument.call(json, Uint8Array)` in `crates/web`.
- Python: `speckit_host.Document.call(json, bytes)` in `crates/python`.

Every command has `"op"`. Every reply has `"ok"`. A refused command
changes nothing and returns
`{"ok": false, "error": {"code": "...", "message": "..."}}`. The message is
a sentence that a front end can show unchanged. An error may add fields,
for example `requested_values` and `allowed_values`.

A successful command other than `table` also returns `"state"`, the whole
view state. A front end redraws from that object. A call can take seconds
for a large record, so call it away from the interface thread and never
from two threads at once.

Arrays cross as raw little-endian float64. JSON never carries a rounded
copy of an array that is used again.

## Commands

| `op` | Fields | Payload in | Payload out |
|---|---|---|---|
| `state` | none | none | none |
| `import` | `session_id`, `name`, `path` or null | file bytes | none |
| `configure_import` | any of the draft fields below | none | none |
| `confirm_import` | none | none | none |
| `discard_import` | none | none | none |
| `set_analysis` | any of `start`, `stop`, `settings`, `uncertainty` | none | none |
| `set_engine` | `engine` from a `describe` reply | none | none |
| `compute_request` | none | none | samples |
| `accept_reply` | `reply`, the engine's header unchanged | result arrays | none |
| `cancel` | none | none | none |
| `engine_restarted` | `message` or null | none | none |
| `page` | `format`: `png`, `svg` or `pdf`; `scale` for PNG | none | file bytes |
| `export` | same as `page` | none | file bytes |
| `table` | none | none | none |
| `save` | `storage`: `embedded` or `linked`; `path` for `linked` | none | archive |
| `open` | `name` | archive bytes | none |
| `provide_source` | `name`, `path` or null | file bytes | none |
| `recompute_as_new` | none | none | none |
| `export_script` | none | none | UTF-8 `.py` |

`session_id` is a UUID that the front end creates.

A file name is legal when it is not empty, is not `.` or `..`, and
contains no `/` or `\`. A name such as `run..1.csv` is legal.

`page` draws the result on screen, including a historical one. `export`
is refused with `not_exportable` until the full result matches the current
settings. Both use the same layout, so the settled canvas and the exported
file are the same page.

## Import

`import` reads the format from the file name: `.npy`, `.npz`, `.csv`,
`.tsv` or `.wav`. It makes a draft and leaves the open session unchanged
until `confirm_import`. An import that is refused leaves both unchanged.

Draft fields that `configure_import` accepts:

- `channel`: a name from `draft.channels`, or null for a 1-D file.
- `sample_rate_hz`, `sample_interval_s`: at most one of them.
- `time_column`: a CSV or TSV column. It excludes `start_time`.
- `start_time`: `{"kind": "seconds", "value": 0.0}` or
  `{"kind": "timestamp", "value": "<RFC 3339>"}`.
- `csv_header`: `detect`, `present` or `absent`. After confirm, a CSV or
  TSV signal stores that choice. Other formats store `null`. Open,
  `provide_source` and the exported script decode with the stored choice.
- `unit`, `gain`, `offset`. The engine uses `gain * x + offset`.
- `repairs`: an ordered list. The only kind is
  `{"kind": "interpolate_nonfinite"}`.

Null clears a field. A missing field keeps its value. The draft reports
`needs`, a list with `channel` or `rate` while something is missing. The
host never fills in a rate. `unit` has no default either; an empty unit is
shown as "unit not given".

`rate_origin` is `file` for WAV, `timestamps` for a time column, `interval`
for a sample interval and `user` for a typed rate. A rate from timestamps
is stored exactly, with its rounding.

Integer WAV samples keep their raw values. A 16-bit sample of `-32768` is
read as `-32768.0`, not as `-1.0`. The file does not say how many volts one
count is, so the user gives that number as `gain`.

Findings are `nan`, `infinity`, `gaps`, `non_uniform_timestamps` and
`clipping`, each with a count and a first index. Clipping is a warning.
Gaps and non-uniform times refuse `confirm_import` with
`time_not_uniform`, because one sample rate cannot describe that record.
Non-finite samples inside the analyzed range refuse `compute_request` with
`nonfinite_samples` unless a repair is recorded.

`interpolate_nonfinite` calls `speckit.dsp.resample_series` on the
calibrated record, with the sample index as time. It fills only samples
that have finite samples on both sides. The engine applies calibration,
then repairs, then the sample range.

## Analysis

The range is `[start, stop)` in samples. `settings` holds keyword
arguments of `SpectrumAnalyzer`: `Jdes`, `Kdes`, `win`, `psll`, `olap`,
`order` and `scheduler`. A new analysis starts from SpecKit's own defaults:
500, 100, `"kaiser"`, 200, `"default"`, 0 and `"vectorized_ltf"`.
`uncertainty` is `{"kind": "analytic" | "empirical", "sigma": 1 | 2 | 3}`
and starts at analytic, 1.

Every edit raises the session revision. The last result stays visible and
`result.current` becomes false. A `set_analysis` that changes nothing is
not an edit: the revision, the result and the replay status stay.

## Engine messages

The schema is `speckit-request/1`. `compute_request` returns this object as
`request`, with the full decoded channel as payload:

```json
{"schema": "speckit-request/1", "id": 7, "op": "compute", "revision": 3,
 "destination": "spectrum", "kind": "full", "sample_rate_hz": 20.0,
 "start": 0, "stop": 8000, "gain": 1.0, "offset": 0.0, "repairs": [],
 "settings": {}, "uncertainty": {"kind": "analytic", "sigma": 1},
 "expected_plan_digest": null}
```

The engine replies with the same `schema`, `id`, `op`, `revision`,
`destination` and `kind`, plus `ok`, `engine`, `plan_digest` and `arrays`,
a list of `[name, length]`. The arrays follow as float64 in that order:
`f`, `asd`, `asd_dev`, `asd_emp_dev`, `nu`, `K`, `band_lower`,
`band_upper` and `one_average`. On failure `ok` is false, `error` is one
string, `"Type: text"`, and `arrays` is empty. The engine never retries on
another backend. `accept_reply` then returns the error `engine_error` with
that text. It also closes the request, so read `state` again.

When `expected_plan_digest` is set, the engine rebuilds the digest first.
If it differs, the reply has `ok` true, the rebuilt `plan_digest`,
`"digest_mismatch": true` and no arrays. Nothing is computed.

The remaining engine operations go from the front end straight to the
engine, with `id` 0:

- `describe` returns `engine`: `backend`, `fallback_reason`, `platform`,
  `versions` and `speckit_wheel_sha256`. Pass it to `set_engine`.
- `warm_up_steps` returns `steps`, a list of `{"id", "title"}`. It is empty
  without Numba.
- `warm_up` takes `step` and compiles that kernel group.
- `use_numpy` switches that engine process to the NumPy fallback until it
  ends and returns `engine`, as `describe` does. A front end sends it only
  after a person accepts the fallback, for example when a step fails.

The host accepts a reply only for the newest request at the current
revision. A stale, cancelled or superseded reply returns
`{"ok": true, "accepted": false, "reason": "..."}`.

A success reply is refused with `bad_reply` unless it carries a valid
engine record, a 64-character plan digest, and, when arrays are present,
the nine named arrays of equal length with a payload of exactly that
size. The host checks that before the ledger accepts the reply. It does
not invent an engine record.

An engine runs one calculation at a time. To cancel, send `cancel`, stop
the engine process or Worker, start another one and send
`engine_restarted`. The last result keeps its own engine label.

## State

```json
{"revision": 3, "session_id": "...", "title": "record.npy", "dirty": true,
 "draft": null,
 "signal": {"source_name": "record.npy", "path_hint": null, "format": "npy",
   "sha256": "...",
   "channel": null, "n_samples": 8000, "sample_rate_hz": 20.0,
   "rate_origin": "user", "time_column": null, "sample_interval_s": null,
   "start_time": null, "unit": "V", "gain": 1.0, "offset": 0.0,
   "repairs": [], "findings": []},
 "analysis": {"start": 0, "stop": 8000, "settings": {},
   "uncertainty": {"kind": "analytic", "sigma": 1}},
 "engine": null, "pending": null, "result": null, "replay": null,
 "can": {"compute": true, "export": false, "save": true,
   "export_script": false, "recompute_as_new": false},
 "limits": {"max_decoded_values": null},
 "python": "compute_spectrum(...)"}
```

`signal.path_hint` is the stored path of a linked source, or null. An app
that can read that path passes the file to `provide_source`. Otherwise it
asks for the file.

`draft` holds the draft fields, `channels`, `needs`, `findings`,
`decoded_values` and `can_confirm`.

`pending` is `{"id", "kind"}` while a request is open.

`result` holds `current`, `historical`, `engine`, `engine_label`,
`plan_digest`, `bins`, `f_min`, `f_max`, `asd_unit`, `band_label`, `notes`
and `summary`. Those labels come from the settings, uncertainty, unit
and engine the result was computed with. A later edit does not relabel
the curve still on screen. `engine_label` is **Numba**, **Serial Numba**
or **NumPy fallback**. A desktop fallback adds its reason as a note.
Other notes report a clipped lower band edge, bins with one average, an
unavailable empirical width, and a page that could not be built.

When no page can be built, for example an all-zero ASD, the arrays and
the table stay. `page` and `export` return a clear error, the message is
in `result.notes`, and save writes no figure.

`table` returns `columns`, a list of `{"name", "unit", "values"}` with null
for a value that is not available, plus `engine_label` and `summary`.

## Save, open and replay

There is no default storage. A front end asks for `embedded` or `linked` at
the first save and passes the answer to `save`. After that the state's
`storage` holds the choice for the open session.

The archive schema is `speckit-session/1`. The host refuses every other
schema with `unsupported_schema`, including the prototype files.

Save writes a result only when that result was computed at the current
revision. After an edit, save stores the new settings without attaching
the old digest, engine or arrays. Saved selections keep the ranges they
were saved with. Open uses the analysis's own `selection_id` and
`signal_ids`.

A session archive is read with limits that follow the value cap. With a
cap, each member may hold 128 bytes per allowed value plus 64 KiB, and
the archive may hold four such members. With no cap, each limit is at
least 64 GiB. Save refuses an archive that open would refuse.

`export_script` is allowed only for a current result, or for an opened
result that has not been edited. The script uses the settings, range,
digest, unit, calibration, repairs and `csv_header` of that result.

After `open`, `replay` is `null` when the saved analysis has no result.
Compute then runs as a normal analysis. When a result was saved,
`replay` holds `status`, `reasons` and `backend_change`:

| `status` | Meaning | What the front end does |
|---|---|---|
| `needs_engine` | no engine has been described yet | sends `describe`, then `set_engine` |
| `needs_source` | a linked file is missing or differs | asks for the file, then `provide_source` |
| `ready` | checksum and version pins match | sends `compute_request` |
| `verified` | the digest matched and the arrays were recomputed | shows the result |
| `mismatch` | a pin, the sample rate, the plan digest, or the source cannot be read | shows the reasons and, when the source is readable, offers a new analysis |

A reason has `code`, `message` and, where they apply, `field`, `saved`,
`current`, `requested_values` and `allowed_values`. Codes are
`missing_source`, `source_unreadable`, `over_limit`, `pin`, `sample_rate`
and `plan_digest`. A `sample_rate` reason sets status `mismatch`, as a
pin does.

`provide_source` identifies the file by length and SHA-256. The supplied
name need not match the saved name. When `path` is given, it becomes the
path hint. A length or checksum difference is an error of that command
(`source_length` or `source_checksum`), not a replay reason.

If an embedded source cannot be decoded, the reason is `source_unreadable`.
If it exceeds the value cap, the reason is `over_limit` with
`requested_values` and `allowed_values`. Status is `mismatch`, the saved
arrays stay visible as historical, and `recompute_as_new` is not offered.

Until `verified`, the saved arrays are drawn with `historical` true and
export stays refused. A verified replay adds `result.comparison`, a list
with one entry per array: `array`, `bin`, `absolute_error`, `relative_error`,
`nan_positions_match` and `lengths_match`. `relative_error` is `null`
when the saved value is 0. The host reports that difference and does not
judge it. `backend_change` is `{"saved", "current"}` when the backend
differs, otherwise `null`. A changed backend alone is reported and is
not a mismatch.

After an edit or `recompute_as_new`, `replay` becomes `null` unless the
source is still missing, in which case `needs_source` stays. Replay does
not become `verified` after that edit, and no comparison with the old
analysis is made.

`recompute_as_new` is the user's explicit consent. It adds a new analysis
beside the saved one. Editing an opened session does the same. A saved
analysis, its arrays and its engine record are never overwritten.
