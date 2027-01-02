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
plant_memory_of_a_file() { sed -i 's/^const OF_NO_FILE: u32 = 0x20;/const OF_NO_FILE: u32 = 0x21;/' "$filter"; }
plant_memory_run_as_a_program() { sed -i 's/^const RUN: u32 = 4;/const RUN: u32 = 8;/' "$filter"; }
plant_other_processor() { sed -i 's/code: EQUAL, holds: 1, fails: 0/code: EQUAL, holds: 1, fails: 1/' "$filter"; }
plant_no_filter() { sed -i 's/    steps.push(answer(KILL));/    steps.push(answer(ALLOW));/' "$filter"; }
plant_no_memory_limit() { sed -i 's/RLIMIT_AS, limits.memory/RLIMIT_AS, limits.memory.saturating_mul(1024)/' "$confine"; }
plant_no_time_limit() { sed -i 's/RLIMIT_CPU, limits.seconds/RLIMIT_CPU, limits.seconds.saturating_mul(1024)/' "$confine"; }
plant_no_output_limit() { sed -i 's/RLIMIT_FSIZE, limits.output/RLIMIT_FSIZE, limits.output.saturating_mul(1024)/' "$confine"; }
plant_reading_anything() { sed -i 's/^    steps.extend(\[unless(call::WRITE, 7)/    if let Some(last) = steps.last_mut() {\n        *last = answer(ALLOW);\n    }\n&/' "$filter"; }

child=crates/convert/src/child.rs
parent=crates/convert/src/parent.rs
program=crates/convert/src/lib.rs

plant_child_not_confined() { sed -i 's/^    filter::turn_on(talk)$/    if limits.seconds == 0 { filter::turn_on(talk) } else { Ok(()) }/' "$confine"; }
plant_parent_panics() { sed -i 's/^    let at_once = request.at_once;/    if std::hint::black_box(true) {\n        std::panic::resume_unwind(Box::new(()));\n    }\n&/; s/^        let fault = Fault::new(Code::ConverterCrashed, "para-convert has/        if std::hint::black_box(true) {\n            std::panic::resume_unwind(Box::new(()));\n        }\n&/' "$program"; }
plant_option_ignored() { sed -i 's/Key::Strict => self.strict.map(Value::from)/Key::Strict => self.strict.map(|own| Value::from(!own))/' crates/convert/src/options.rs; }
plant_report_trusted() { sed -i 's/find(|(own, _)| own == code)/find(|(own, _)| own != code)/' "$child"; }
# Both guards: the look before the work, and the link that fails if the name is taken by its end.
plant_overwrites() { sed -i 's/^        if !is_forced {$/        if !is_forced \&\& path.as_os_str().is_empty() {/; s/^    if is_forced {$/    if is_forced || !path.as_os_str().is_empty() {/' "$parent"; }
plant_leaves_temporary() { sed -i 's/^            drop(fs::remove_file(path));$/            drop(path);/' "$parent"; }
plant_waits_for_a_pipe() { sed -i 's/const OPEN_FLAGS: i32 = 0o4000 | 0o400;/const OPEN_FLAGS: i32 = 0o400;/' "$parent"; }
plant_turned_the_wrong_way() { sed -i 's/^        6 => (true, false, true),/        6 => (true, true, false),/; s/^        8 => (true, true, false),/        8 => (true, false, true),/' crates/convert/src/picture.rs; }
plant_damage_forgotten() { sed -i 's/^        is_whole \&= layer.is_whole;/        is_whole = layer.is_whole;/' crates/convert/src/layers.rs; }
plant_damage_passed_over() { sed -i 's/^    if missing.is_damaged {/    if missing.is_damaged \&\& missing.is_limited {/' "$child"; }
plant_wrong_order() { sed -i 's/^            tell(number, convert(job));/            tell(jobs.len().saturating_sub(number).saturating_sub(1), convert(job));/' "$parent"; }
plant_terminal_obeyed() { sed -i 's/if c.is_control() { char::REPLACEMENT_CHARACTER }/if c == char::MAX { char::REPLACEMENT_CHARACTER }/' "$program"; }

encode=crates/convert/src/encode.rs

plant_turned_twice() { sed -i 's/\[0, 3, 0, 0, 0, 1, 0, 1\]/[0, 3, 0, 0, 0, 1, 0, 8]/' crates/convert/src/notes.rs; }
plant_metadata_lost() { sed -i '/^fn jpeg(/,/^}/s/exif: notes.exif.as_deref(),/exif: notes.exif.as_deref().filter(|own| own.is_empty()),/' "$encode"; }
plant_quality_ignored() { sed -i 's/quality: settings.quality(),/quality: settings.quality().max(90),/' "$encode"; }
plant_chroma_ignored() { sed -i "s/None | Some(Chroma::Full) => Colours::Full,/None | Some(Chroma::Full) => Colours::HalfAcross,/" "$encode"; }
plant_useless_option_ignored() { sed -i 's/("chroma", !is_jpeg \&\& /("chroma", is_jpeg \&\& /' crates/convert/src/options.rs; }

format=crates/convert/src/format.rs

plant_two_commits() { sed -i '/^paranoid-avif = /s/rev = "......./rev = "0000000/' Cargo.toml; }
plant_tga_as_icon() { sed -i 's/^    list > 6 \&\& /    list > 0 \&\& /' "$format"; }
plant_told_format_ignored() { sed -i 's/settings.from.or_else(|| Format::of(&data)).or(by_name)/Format::of(\&data).or(settings.from).or(by_name)/' "$child"; }
plant_inks_not_told() { sed -i 's/picture.inks == Inks::ByRule/picture.inks == Inks::None/' crates/convert/src/child.rs; }
plant_avif_as_heic() { sed -i 's/if has(&\[b"avif", b"avis"\])/if has(\&[b"avix", b"avis"])/' "$format"; }
plant_pages_not_told() { sed -i 's/count: tiff.map_or(1, Tiff::pages),/count: tiff.map_or(1, Tiff::pages).min(1),/' crates/convert/src/decode.rs; }
plant_incomplete_not_told() { sed -i 's/let is_cut = is_damaged || lost == Lost::Perhaps;/let is_cut = lost == Lost::Perhaps;/' "$child"; }
plant_same_file_twice() { sed -i 's/taken.insert(true_name(path), number)/taken.insert(true_name(path).join(path), number)/' "$parent"; }
plant_killed_not_told() { sed -i 's/_ => failed(ended(status)),/_ => failed(Fault::new(Code::Corrupt, ended(status).message)),/' "$parent"; }
plant_private_file_shown() { sed -i 's/file.set_permissions(old.permissions)/file.metadata().map(|own| own.permissions() == old.permissions).map(drop)/' "$parent"; }
plant_device_replaced() { sed -i 's/if !about.is_file() {/if about.is_dir() {/' "$parent"; }
plant_raises_limits() { sed -i 's/most.min(old.current).min(old.most)/most.max(old.current.min(1)).max(old.most.min(1))/' "$confine"; }
plant_lasts_for_ever() { sed -i 's/alarm(limits.lasting);/alarm(limits.lasting.saturating_mul(1024));/' "$confine"; }
plant_shared_defaults_unbounded() { sed -i 's/path.len() > LONGEST_PATH/path.len().min(9) > LONGEST_PATH/' crates/convert/src/request.rs; }
plant_density_not_turned() { sed -i 's/if picture.orientation > 4 {/if picture.orientation > 8 {/' "$child"; }
plant_odd_facts() { sed -i 's/\[_, _, 0, 0 | 1\]/[_, _, _, 0 | 1]/' crates/convert/src/notes.rs; }
plant_read_while_written() { sed -i 's/readers.iter().any(|own| own != number)/readers.iter().all(|own| own == number)/' "$parent"; }
plant_new_folder_twice() { sed -i 's/Component::ParentDir => drop(name.pop()),/Component::ParentDir => name.push(".."),/' "$parent"; }
plant_answer_unbounded() { sed -i 's/told_length(place).saturating_mul(2)/told_length(place).min(1)/' "$parent"; }
plant_depth_lost() { sed -i 's/matches!(self, Self::Png | Self::Pnm | Self::Pam)/matches!(self, Self::Pnm | Self::Pam)/' "$format"; }
plant_phone_photo_turned_twice() { sed -i 's/if picture.orientation != 1 || picture.is_turned {/if picture.orientation != 1 || (picture.is_turned \&\& picture.count == 0) {/' "$child"; }
plant_tiff_exif_lost() { sed -i 's/^            exif,$/            exif: exif.filter(Vec::is_empty),/' crates/convert/src/decode.rs; }
plant_damaged_exif_not_told() { sed -i 's/tells_notes: exif.is_some() || !has_exif,/tells_notes: exif.is_some() || has_exif,/' crates/convert/src/decode.rs; }
plant_talk_not_allowed() { sed -i 's/unless(0, 1), answer(ALLOW), unless(talk, 1)/unless(0, 1), answer(ALLOW), unless(0, 1)/' "$filter"; }
plant_other_font_not_told() { sed -i 's/Ok(Picture { missing, is_font_other: fonts.is_other(),/Ok(Picture { missing, is_font_other: !fonts.is_other(),/' crates/convert/src/decode.rs; }
plant_font_index_lost() { sed -i 's/^        at = at.saturating_add(length);/        at = at.saturating_add(length).saturating_add(1);/' crates/convert/src/fonts.rs; }
plant_packed_damage_not_told() { sed -i 's/let is_sound = \(.*\)end.ends_with(&length));/let is_sound =\n            \1end.ends_with(\&length[..0]));/' crates/convert/src/gzip.rs; }
plant_no_family_is_one() { sed -i 's/Wanted::Name("")))/Wanted::Name("?")))/' crates/convert/src/talk.rs; }
plant_font_not_skipped() { sed -i 's/^                skip(talk, length)?;/                skip(talk, length.min(1))?;/' crates/convert/src/talk.rs; }
plant_folders_seen_forgotten() { sed -i 's/^        let Ok(entries) = fs::read_dir(folder)/        self.seen.remove(\&(own.dev(), own.ino()));\n&/' crates/convert/src/fonts.rs; }
plant_style_not_told() { sed -i 's/is_exact: is_asked_for && self.has_style(ask)/is_exact: is_asked_for || self.has_style(ask)/' crates/convert/src/fonts.rs; }
plant_loose_fuzz_pin() { sed -i 's/^libfuzzer-sys = "=/libfuzzer-sys = "/' fuzz/Cargo.toml; }
plant_system_fonts_hidden() { sed -i 's/folders.iter().flat_map(/folders.iter().take(1).flat_map(/' crates/convert/src/fonts.rs; }
plant_sync_forgotten() { sed -i 's/^    .*file.sync_all().*;$/    #[cfg(test)]\n&/' crates/convert/src/parent.rs; }
plant_rename_failure_not_told() { sed -i 's/^        fs::rename(&own, path).map_err(wrong)?;/        drop(fs::rename(\&own, path));/' crates/convert/src/parent.rs; }
plant_placeholder_first() { sed -i 's/^    match rename_new(&own, path) {/    drop(OpenOptions::new().write(true).create_new(true).open(path).map_err(wrong)?);\n    match fs::rename(\&own, path) {/; /^use para_confine::rename_new;/d' crates/convert/src/parent.rs; }
plant_failed_sync_not_told() { sed -i 's/^    file.sync_all().map_err(wrong)?;$/    drop(file.sync_all());/' crates/convert/src/parent.rs; }
plant_lost_permissions_not_told() { sed -i 's/^        \(file\..*old\.permissions.*\)\.map_err(wrong)?;$/        drop(\1);/' crates/convert/src/parent.rs; }
plant_confined_in_part() { sed -i 's/^    limit("no image of a crash", RLIMIT_CORE, 0)?;$/    drop(limit("no image of a crash", RLIMIT_CORE, 0));/' crates/confine/src/lib.rs; }
plant_failed_read_is_the_end() { sed -i 's/^            .map_err(|error| Fault::new(Code::InputUnreadable, error.to_string()))?;$/            .unwrap_or(0);/' crates/convert/src/child.rs; }
plant_grid_forgets_a_direction() { sed -i 's/^            at = at.saturating_add(stride);/            at = at.saturating_add(stride \/ 2);/' crates/color/src/table.rs; }
plant_black_not_lowered() { sed -i 's/^        let \[\[a, b, c\], \[x, y, z\]\] = \[D50, self.black\];/        let [[a, b, c], [x, y, z]] = [D50, self.black.map(|own| own * 0.5)];/' crates/color/src/profile.rs; }
plant_old_lab_taken_for_new() { sed -i 's/Meaning::OldLab => lab(65_535.0 \/ 65_280.0),/Meaning::OldLab => lab(65_535.0 \/ 65_536.0),/' crates/color/src/table.rs; }
plant_profile_goes_nowhere() { sed -i 's/_ if to == Format::Png \&\& !is_wished => {/_ if to == Format::Png || !is_wished => {/' crates/convert/src/colours.rs; }
plant_srgb_made_again() { sed -i 's/^    if is_srgb {/    if is_srgb \&\& is_wished {/' crates/convert/src/colours.rs; }
plant_clipping_not_told() { sed -i 's/report.warn("gamut_reduced", is_clipped);/report.warn("gamut_reduced", is_clipped \&\& is_wished);/' crates/convert/src/colours.rs; }
plant_inks_by_rule_always() { sed -i 's/own.kind() == Kind::Inks)/own.kind() == Kind::Grey)/' crates/convert/src/colours.rs; }
plant_best_black_for_screens() { sed -i 's/Kind::Rgb => data.has(&SCREEN)?,/Kind::Rgb => data.has(\&SCREEN)? \&\& !is_newer,/' crates/color/src/profile.rs; }
plant_losing_profile_goes_along() { sed -i 's/^        if let Some(profile) = notes.cicp.and_then(by_numbers) {/    if let Some(profile) = None/; s/^        Word::Srgb => {$/        Word::Srgb if to == Format::Jpeg => return Ok((raster, false)),\n&/' crates/convert/src/colours.rs; }
plant_adobes_sign_not_seen() { sed -i 's/== b"R03")/== b"R98")/' crates/convert/src/notes.rs; }
plant_unseen_colours_told() { sed -i 's/^        self.is_clipped = is_clipped;/        self.is_clipped |= is_clipped;/' crates/color/src/srgb.rs; }
plant_made_srgb_forgotten() { sed -i 's/^                is_made_srgb: true,/                is_made_srgb: false,/' crates/convert/src/decode.rs; }
plant_profile_beside_numbers_lost() { sed -i 's/is_weaker && notes.icc.is_some() && notes.cicp.and_then(by_numbers).is_none()/notes.icc.is_some() \&\& (is_weaker || matches!(self, Self::Numbers(_)))/' crates/convert/src/colours.rs; }
plant_unused_numbers_told() { sed -i '/^            notes.cicp = None;$/d' crates/convert/src/colours.rs; }
plant_film_slower() { sed -i 's/^        if rest == 0 {$/        if rest == 0 \&\& own == 0 {/' crates/convert/src/animate.rs; }
plant_last_picture_lost() { sed -i 's/^            self.write(last, shown.unwrap_or(2))?;$/            if let Some(shown) = shown {\n                self.write(last, shown)?;\n            }/' crates/convert/src/animate.rs; }
plant_plays_once_more() { sed -i 's/more.saturating_sub(1)/more.saturating_sub(0)/' crates/convert/src/animate.rs; }
plant_film_unlimited() { sed -i 's/{ 4 } else { 50 };/{ 4 } else { 5_000 };/' crates/convert/src/film.rs; }
plant_cut_film_not_told() { sed -i 's/self.number != self.count;/self.number > self.count;/' crates/convert/src/film.rs; }
plant_forgotten_end_not_told() { sed -i 's/film.is_cut = !has_end(data);/film.is_cut = !has_end(data) \&\& data.is_empty();/' crates/convert/src/decode.rs; }
plant_cover_not_told() { sed -i 's/film.has_cover = !animation.default_is_first;/film.has_cover = !animation.default_is_first \&\& animation.plays > 9;/' crates/convert/src/decode.rs; }
plant_grey_film_coloured() { sed -i 's/    info.channels().count() < 3/    info.channels().count() < 1/' crates/convert/src/decode.rs; }
plant_put_back_forgotten() { sed -i 's/^        self.undo = match layer.after {$/        let after = if layer.at.0 > 0 { After::Stays } else { layer.after };\n        self.undo = match after {/' crates/convert/src/layers.rs; }
plant_lost_film_not_told() { sed -i 's/Ok(if is_lost { Lost::Film }/Ok(if is_lost \&\& data.is_empty() { Lost::Film }/' crates/convert/src/decode.rs; }
plant_cut_webp_not_told() { sed -i 's/film.missing.is_damaged = is_cut_webp(data);/film.missing.is_damaged = is_cut_webp(data) \&\& data.is_empty();/' crates/convert/src/decode.rs; }
plant_times_rounded() { sed -i 's/            return if self.clock > 0 \&\& apart/            return if self.clock > 100_000_000 \&\& apart/' crates/convert/src/track.rs; }
plant_same_not_joined() { sed -i 's/in_a_gif(own, has_alpha) == in_a_gif(other, has_alpha))/in_a_gif(own, false) == in_a_gif(other, has_alpha))/' crates/convert/src/picture.rs; }
plant_fine_clock_rounded() { sed -i 's/let most = common(time.above, time.below);/let most = common(time.above, 1);/' crates/convert/src/animate.rs; }
plant_rounding_forgotten() { sed -i 's/self.late = told.checked_signed_diff(wanted)/self.late = told.checked_signed_diff(told)/' crates/convert/src/animate.rs; }

number=crates/number/src
calc=crates/calc/src

plant_guess_not_put_right() { sed -i 's/^    if borrow {$/    if borrow \&\& divisor.is_empty() {/' "$number/natural.rs"; }
plant_rounded_inward() { sed -i 's/let is_away = lost && is_negative == (toward == Toward::Less);/let is_away = lost \&\& is_negative != (toward == Toward::Less);/' "$number/bounds.rs"; }
plant_rest_of_a_series_forgotten() { sed -i 's/let most = term.size().high.times_bit(1);/let most = term.size().high.times_bit(-200);/' "$number/functions.rs"; }
plant_digits_from_one_bound() { sed -i 's/if low != high && !is_near {/if low != high \&\& !is_near \&\& high.size >= limit {/' "$number/decimal.rs"; }
# shellcheck disable=SC2016 # the marks are Markdown's
plant_taken_for_one() { sed -i '/^    \/\/ As in `with_digits`.$/{n;s/saturating_sub(1)/saturating_add(1)/}' "$number/decimal.rs"; }
plant_marked_exact() { sed -i 's/^                is_exact: false,$/                is_exact: digits.place == 0,/' "$number/decimal.rs"; }
plant_hidden_by_a_power() { sed -i 's/            if is_partial {/            if is_partial \&\& steps > 4000 {/' "$number/value.rs"; }
plant_chain_without_end() { sed -i 's/^const MOST_STEPS: u32 = 400;/const MOST_STEPS: u32 = 4_000_000;/' "$number/value.rs"; }
plant_percent_of_nothing() { sed -i 's/if is_percentage && !is_share {/if is_percentage \&\& !is_share \&\& !is_less {/' "$calc/evaluate.rs"; }
plant_read_one_way() { sed -i 's/^        divided.map(|before| {$/        divided.filter(|_| self.at == 0).map(|before| {/' "$calc/read.rs"; }
plant_angle_without_its_unit() { sed -i 's/if is_simple { "°" } else { " deg" }/if is_simple { "°" } else { " " }/' "$calc/read.rs"; }
plant_nested_without_end() { sed -i 's/if self.depth >= MOST_DEPTH {/if self.depth > MOST_DEPTH {/' "$calc/read.rs"; }
plant_history_for_everybody() { sed -i 's/^const FILE_MODE: u32 = 0o600;/const FILE_MODE: u32 = 0o644;/' "$calc/history.rs"; }
plant_other_window_forgotten() { sed -i 's/^    let mut rows = read(&path)?;/    let mut rows = Vec::new();/' "$calc/history.rs"; }
plant_link_replaced() { sed -i 's/let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());/let path = path.to_owned();/' "$calc/history.rs"; }
plant_old_preview_goes_on() { sed -i 's/^            stop.store(true, Ordering::Relaxed);/            stop.store(false, Ordering::Relaxed);/' "$calc/worker.rs"; }
plant_entered_and_forgotten() { sed -i 's/self.asks.retain(|ask| !matches!(ask, Ask::Preview(..)));/self.asks.clear();/' "$calc/worker.rs"; }
plant_one_click_inserts() { sed -i 's/MouseButton::Left) if count == 2 => {/MouseButton::Left) if count <= 2 => {/' "$calc/tape.rs"; }
# shellcheck disable=SC2016 # the marks are Markdown's
plant_package_without_a_word() { sed -i '/^| `gethostname` |/d' docs/dependencies.md; }
plant_angles_in_two_units() { sed -i 's/^            if is_angle(&sum) {/            if is_angle(\&sum) \&\& self.depth == 50 {/' "$calc/read.rs"; }
plant_work_for_nothing() { sed -i 's/^pub(crate) const STEP: u64 = 128;/pub(crate) const STEP: u64 = 1;/' "$number/work.rs"; }
plant_far_bounds_taken_for_a_tie() { sed -i 's/^const NOTHING: i64 = -64;/const NOTHING: i64 = 64;/' "$number/decimal.rs"; }
plant_unwritten_row_forgotten() { sed -i 's/^        self.waiting.push(change.clone());/        self.waiting.clear();\n&/' "$calc/history.rs"; }
plant_last_entry_lost() { sed -i 's/while !self.thread.is_finished() \&\&/while self.thread.is_finished() \&\&/' "$calc/worker.rs"; }
plant_long_line_cut() { sed -i 's/^const MOST_LINE: usize = MOST_BYTES \* 4;/const MOST_LINE: usize = MOST_BYTES;/' "$calc/window.rs"; }
