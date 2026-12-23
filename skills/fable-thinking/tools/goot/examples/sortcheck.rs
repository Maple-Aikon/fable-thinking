use std::io::{self, BufRead};

/// A standalone harness that drives the crate's py_sort over a corpus and
/// prints the permutation it produced, so a Python script can compare it
/// against CPython's own list.sort(reverse=True).
fn main() {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = line.unwrap();
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let mut v: Vec<(f64, usize)> = Vec::new();
        for (i, tok) in t.split(',').enumerate() {
            let s = tok.trim();
            let x: f64 = if s == "nan" {
                f64::NAN
            } else if s == "inf" {
                f64::INFINITY
            } else if s == "-inf" {
                f64::NEG_INFINITY
            } else {
                s.parse().unwrap()
            };
            v.push((x, i));
        }
        goot::py_sort::sort_desc(&mut v);
        let out: Vec<String> = v.iter().map(|x| x.1.to_string()).collect();
        println!("{}", out.join(","));
    }
}
