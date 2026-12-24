//! results.csv + results.meta.json loader.
use crate::types::*;
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

/// Name of the results table written by the generated script.
pub const RESULTS_CSV: &str = "results.csv";
/// Name of the results metadata written by the generated script.
pub const RESULTS_META: &str = "results.meta.json";

/// A result must be an ordinary file, not a link, pipe, device or directory.
fn regular_file(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT, including junctions and other redirects.
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    metadata.is_file()
}

/// Reads one result file, telling "not written" apart from "cannot be read" (#207).
/// Check the named entry before opening (especially pipes), then read the same
/// opened file after validating its type. On Unix O_NONBLOCK/O_NOFOLLOW also
/// prevent a concurrent replacement with a pipe or symlink from blocking or
/// redirecting the open.
fn read_result_file(path: &Path, name: &str) -> Result<String, ResultsError> {
    let io_error = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ResultsError::Missing(name.into())
        } else {
            ResultsError::Io {
                path: path.display().to_string(),
                message: e.to_string(),
            }
        }
    };
    let nonregular = || ResultsError::Io {
        path: path.display().to_string(),
        message: "expected a regular result file (not a link or special file)".into(),
    };
    if !regular_file(&std::fs::symlink_metadata(path).map_err(io_error)?) {
        return Err(nonregular());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open the entry, not its symlink target.
        options.custom_flags(0x00200000);
    }
    let mut file = options.open(path).map_err(io_error)?;
    if !regular_file(&file.metadata().map_err(io_error)?) {
        return Err(nonregular());
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io_error)?;
    Ok(text)
}

/// results.meta.json.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ResultsMeta {
    /// File format name; must be `simpylink-results`.
    pub format: String,
    /// File format version; must be 1.
    pub format_version: u32,
    /// Model name the results belong to.
    pub model: String,
    /// Run status reported by the script (`ok` or `error`).
    pub status: String,
    /// Error message when `status` is `error`; `None` otherwise.
    pub error: Option<String>,
    /// Number of time samples in the CSV file.
    pub num_samples: usize,
    /// Logged channels in CSV column order (after `time`).
    pub channels: Vec<MetaChannel>,
}

/// Channel metadata.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MetaChannel {
    /// Channel name (CSV column header).
    pub name: String,
    /// SID of the logging block.
    pub block_sid: u32,
    /// Input port of the logging block (1-based).
    pub port: u32,
    /// 1-based element of a vector signal; absent for scalars and older files (#164).
    #[serde(default)]
    pub element: Option<u32>,
}

/// Parses a number written by Python repr().
pub fn parse_number(s: &str) -> Option<f64> {
    match s {
        "nan" => Some(f64::NAN),
        "inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        _ => s.parse().ok(),
    }
}

/// Parses meta JSON.
pub fn parse_meta(text: &str) -> Result<ResultsMeta, ResultsError> {
    let m: ResultsMeta =
        serde_json::from_str(text).map_err(|e| ResultsError::Meta(e.to_string()))?;
    if m.format != "simpylink-results" || m.format_version != 1 {
        return Err(ResultsError::Meta("unsupported results format".into()));
    }
    Ok(m)
}

/// Parses the CSV into header and rows.
pub fn parse_csv(text: &str) -> Result<(Vec<String>, Vec<Vec<f64>>), ResultsError> {
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let n = if lines.last() == Some(&"") {
        lines.len() - 1
    } else {
        lines.len()
    };
    if n == 0 {
        return Err(ResultsError::Csv {
            line: 1,
            message: "empty file".into(),
        });
    }
    let header: Vec<String> = lines[0].split(',').map(str::to_string).collect();
    let mut rows = vec![];
    for (i, l) in lines[1..n].iter().enumerate() {
        let lineno = i + 2;
        if l.is_empty() {
            return Err(ResultsError::Csv {
                line: lineno,
                message: "empty line".into(),
            });
        }
        let cells: Vec<&str> = l.split(',').collect();
        if cells.len() != header.len() {
            return Err(ResultsError::Csv {
                line: lineno,
                message: format!("expected {} columns, found {}", header.len(), cells.len()),
            });
        }
        let mut row = vec![];
        for c in cells {
            row.push(parse_number(c).ok_or_else(|| ResultsError::Csv {
                line: lineno,
                message: format!("invalid number '{c}'"),
            })?);
        }
        rows.push(row);
    }
    Ok((header, rows))
}

/// Loads and validates the result files in `out_dir`.
pub fn load_results(out_dir: &Path) -> Result<SimResults, ResultsError> {
    let meta_text = read_result_file(&out_dir.join(RESULTS_META), RESULTS_META)?;
    let meta = parse_meta(&meta_text)?;
    if meta.status == "error" {
        return Err(ResultsError::Reported(
            meta.error.unwrap_or_else(|| "unknown error".into()),
        ));
    }
    if meta.status != "ok" {
        return Err(ResultsError::Meta("unknown status".into()));
    }
    let csv = read_result_file(&out_dir.join(RESULTS_CSV), RESULTS_CSV)?;
    let (header, rows) = parse_csv(&csv)?;
    if header.first().map(String::as_str) != Some("time") {
        return Err(ResultsError::Csv {
            line: 1,
            message: "first column must be 'time'".into(),
        });
    }
    let names: Vec<&str> = meta.channels.iter().map(|c| c.name.as_str()).collect();
    if header[1..].iter().map(String::as_str).collect::<Vec<_>>() != names {
        return Err(ResultsError::Csv {
            line: 1,
            message: "header does not match channels".into(),
        });
    }
    if rows.len() != meta.num_samples {
        return Err(ResultsError::Meta(format!(
            "num_samples is {} but CSV has {} rows",
            meta.num_samples,
            rows.len()
        )));
    }
    let time = rows.iter().map(|r| r[0]).collect();
    let channels = meta
        .channels
        .iter()
        .enumerate()
        .map(|(i, c)| Channel {
            name: c.name.clone(),
            block_sid: c.block_sid,
            port: c.port,
            element: c.element,
            values: rows.iter().map(|r| r[i + 1]).collect(),
        })
        .collect();
    Ok(SimResults {
        model: meta.model,
        time,
        channels,
    })
}
