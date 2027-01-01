# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

lib=crates/json/src/lib.rs
read=crates/json/src/read.rs
write=crates/json/src/write.rs
tests=crates/json/tests/json.rs

plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/json/Cargo.toml; }
plant_short_git_commit() { sed -i 's|^proptest = .*|proptest = { git = "https://example.invalid/proptest", rev = "0123456" }|' Cargo.toml; }
plant_forgotten_crate() { sed -i '/^para-json$/d' tools/panic-crates.txt; }
plant_unjustified_dependency() { sed -i 's/^proptest = .*/&\nplanted = "=1.0.0"/' Cargo.toml; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/json/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$lib"; }
plant_unexplained_constant() { printf '\npub const PLANTED: usize = 12_345;\n' >> "$lib"; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$lib"; }
# shellcheck disable=SC2016 # the variable is for the planted script
plant_unquoted_variable() { sed -i 's|^copy=.*|copy=$PWD/.cache/deny; ls $copy|' tools/deny; }
plant_script_not_executable() { chmod -x tools/deny; }
plant_stale_plant() { sed -i 's/use crate::{Object, Value};\$/use crate::absent;$/' tools/plants.sh; }
plant_unformatted() { sed -i 's/^use crate::{Object, Value};$/use   crate::{Object, Value};/' "$write"; }
plant_unwrap() { sed -i 's/self.0.parse().ok()/Some(self.0.parse().unwrap())/' crates/json/src/value.rs; }
plant_unsafe_block() { printf '\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$write"; }
plant_unchecked_sum() { sed -i 's/self.at = self.at.saturating_add(bytes);/self.at += bytes;/' "$read"; }
plant_manifest_warning() { sed -i 's/^publish.workspace = true/&\nplanted = true/' crates/json/Cargo.toml; }
plant_refused_licence() { sed -i 's/^allow = \["MIT", /allow = [/' deny.toml; }
plant_dev_dependencies_unseen() { sed -i '/dev-dependencies\\\]/d' tools/deny; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$lib"; }
# In the release build alone, which is the one panic-sites reads: the tests would catch it first.
plant_new_panic() { sed -i '/fn run(/,/^    }/s/^        let rest = self.text.get(self.at..).unwrap_or_default();$/        #[cfg(not(debug_assertions))]\n        let _ = self.text.split_at(self.at);\n&/' "$read"; }
plant_depth_off_by_one() { sed -i 's/self.open >= self.limits.depth/self.open > self.limits.depth/' "$read"; }
plant_names_not_counted() { sed -i '/let start = self.at;/{n;/self.count()?;/d}' "$read"; }
plant_repeated_member() { sed -i 's/if !names.insert(name.clone()) {/if !names.insert(name.clone()) \&\& name.is_empty() {/' "$read"; }
plant_leading_zero() { sed -i "s/ && (whole.len() == 1 || !whole.starts_with('0'))//" "$read"; }
# A second minus sign: no table has it, so that Python alone can tell.
plant_number_python_refuses() { sed -i "s/let whole = self.run(|byte| byte.is_ascii_digit());/let whole = self.run(|byte| byte.is_ascii_digit() || byte == b'-');/" "$read"; }
plant_unescaped_control() { sed -i "s/^            '.t' => .*/&\n            '\\\\u{1}' => f.write_char(c)?,/" "$write"; }
plant_terminal_control() { sed -i "s/c if c.is_control() =>/c if c < ' ' =>/" "$write"; }
plant_wrong_column() { sed -i 's/last.chars().count()/last.len()/' "$read"; }
plant_endless_loop() { sed -i "s/^        self.run(|byte| matches!(byte, b' ' .*/        while self.peek() == Some(b' ') {\n            std::hint::spin_loop();\n        }\n&/" "$read"; }
plant_lost_test() { sed -i '/^fn escapes_stand_for_characters/,/^}/d' "$tests"; sed -i 'N;/^#\[test\]\n$/d;P;D' "$tests"; }

confine=crates/confine/src/lib.rs
filter=crates/confine/src/filter.rs

plant_unsafe_elsewhere() { printf '\n#[expect(unsafe_code, reason = "planted")]\nfn planted() {}\n' >> "$lib"; }
plant_memory_run_as_a_program() { sed -i 's/^const RUN: u32 = 4;/const RUN: u32 = 8;/' "$filter"; }
plant_other_processor() { sed -i 's/code: EQUAL, holds: 1, fails: 0/code: EQUAL, holds: 1, fails: 1/' "$filter"; }
plant_no_filter() { sed -i 's/    steps.push(answer(KILL));/    steps.push(answer(ALLOW));/' "$filter"; }
plant_no_memory_limit() { sed -i 's/RLIMIT_AS, limits.memory/RLIMIT_AS, limits.memory.saturating_mul(1024)/' "$confine"; }
plant_no_time_limit() { sed -i 's/RLIMIT_CPU, limits.seconds/RLIMIT_CPU, limits.seconds.saturating_mul(1024)/' "$confine"; }
plant_no_output_limit() { sed -i 's/RLIMIT_FSIZE, limits.output/RLIMIT_FSIZE, limits.output.saturating_mul(1024)/' "$confine"; }
plant_reading_anything() { sed -i 's/unless(call::READ, 4), load(FIRST), unless(0, 1)/unless(call::READ, 4), load(FIRST), unless(0, 0)/' "$filter"; }
