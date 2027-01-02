//! Each line of the input, and what it comes to: for comparing with other calculators.
#![expect(clippy::print_stdout, reason = "this is what it is for")]

use std::io::BufRead as _;

fn main() -> std::io::Result<()> {
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let mut work = para_number::Work::default();
        match para_calc::answer(&line, None, &mut work) {
            Ok(answer) => {
                let sign = if answer.is_exact { "=" } else { "~" };
                println!("{line}\t{sign}\t{}\t{}", answer.text, answer.formula);
            }
            Err(fault) => println!("{line}\t!\t{} {:?}", fault.message, fault.at),
        }
    }
    Ok(())
}
