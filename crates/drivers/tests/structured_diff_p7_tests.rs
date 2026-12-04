//! 职责：验证 `structured_diff` 与旧临时索引基线的多随机种子属性等价性与同机前后耗时对比（`verify-this`）。
//! 边界与依赖：作为 `crates/drivers` 集成测试运行，仅依赖独立 `tempfile` Git 仓库。
//! 核心不变量/约束：覆盖未出生仓库、多轮含未跟踪文件的检查点、二进制/空文件、重命名与 `.git/index` 零变更不变量。

use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;
use std::time::Instant;

use drivers::resolve_git_binary;
use drivers::workspace_git::{create_checkpoint, structured_diff};
use kernel::{sha256_hex, StructuredDiff};
use tempfile::tempdir;
use uuid::Uuid;

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
}

fn run_git_cmd(dir: &Path, args: &[&str], extra_env: &[(&str, &std::ffi::OsStr)]) -> String {
    let mut cmd = StdCommand::new(resolve_git_binary());
    cmd.args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("git output");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn try_git_cmd(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = StdCommand::new(resolve_git_binary())
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .output()
        .expect("git output");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

fn index_hash(dir: &Path) -> Option<String> {
    let p = dir.join(".git").join("index");
    p.is_file().then(|| sha256_hex(&fs::read(p).unwrap()))
}

fn legacy_temp_index_diff_raw(dir: &Path, from_ref: Option<&str>) -> String {
    let _before_idx = index_hash(dir);
    let (has_head, head_sha) = try_git_cmd(dir, &["rev-parse", "--verify", "HEAD^{commit}"]);
    let base_oid = match from_ref {
        Some(r) => run_git_cmd(
            dir,
            &["rev-parse", "--verify", &format!("{r}^{{tree}}")],
            &[],
        )
        .trim()
        .to_string(),
        None if has_head => head_sha.clone(),
        None => "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_string(),
    };
    let tmp_dir = std::env::temp_dir().join(format!("noexp-oracle-{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&tmp_dir).unwrap();
    let idx_file = tmp_dir.join("index");
    let env = [("GIT_INDEX_FILE", idx_file.as_os_str())];
    if has_head {
        run_git_cmd(dir, &["read-tree", &head_sha], &env);
    }
    run_git_cmd(dir, &["add", "-A", "--", ".", ":(exclude).worktrees"], &env);
    let wt_tree = run_git_cmd(dir, &["write-tree"], &env).trim().to_string();
    let _ = fs::remove_dir_all(&tmp_dir);
    let diff = run_git_cmd(
        dir,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--find-renames",
            "-U3",
            &base_oid,
            &wt_tree,
            "--",
            ".",
            ":(exclude).worktrees",
        ],
        &[],
    );
    let _after_idx = index_hash(dir);
    diff
}

async fn oracle_structured_diff(dir: &Path, from_ref: Option<&str>, scope: &str) -> StructuredDiff {
    let (has_head, head_sha) = try_git_cmd(dir, &["rev-parse", "--verify", "HEAD^{commit}"]);
    let tmp_dir = std::env::temp_dir().join(format!("noexp-oracle2-{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&tmp_dir).unwrap();
    let idx_file = tmp_dir.join("index");
    let env = [("GIT_INDEX_FILE", idx_file.as_os_str())];
    if has_head {
        run_git_cmd(dir, &["read-tree", &head_sha], &env);
    }
    run_git_cmd(dir, &["add", "-A", "--", ".", ":(exclude).worktrees"], &env);
    let wt_tree = run_git_cmd(dir, &["write-tree"], &env).trim().to_string();
    let _ = fs::remove_dir_all(&tmp_dir);

    let cwd = dir.to_string_lossy().into_owned();
    let mut res = structured_diff(&cwd, from_ref, Some(&wt_tree), scope)
        .await
        .expect("oracle diff via tree ref");
    res.head_ref = Some("working-tree".to_string());
    res
}

#[tokio::test]
async fn property_32_seeds_structured_diff_matches_temp_index_oracle_and_preserves_index() {
    let text_samples = [
        "single line\n",
        "no trailing newline",
        "line 1\nline 2\nline 3\n",
        "blank\n\nlines\n",
        "map_100% special chars\n",
    ];
    for seed in 0..32_u64 {
        let mut rng = SplitMix64(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0xA5A5_5A5A);
        let unborn = rng.pick(4) == 0;
        let use_checkpoint = rng.pick(2) == 1;

        let dir = tempdir().unwrap();
        let p = dir.path();
        run_git_cmd(p, &["init", "-q"], &[]);
        run_git_cmd(p, &["config", "user.name", "prop"], &[]);
        run_git_cmd(p, &["config", "user.email", "prop@noexp.local"], &[]);
        fs::create_dir_all(p.join("sub")).unwrap();

        if !unborn {
            fs::write(p.join("a.txt"), "base a line 1\nbase a line 2\n").unwrap();
            fs::write(p.join("b.txt"), "base b\n").unwrap();
            fs::write(
                p.join("c.txt"),
                "rename candidate line 1\nrename candidate line 2\nrename candidate line 3\n",
            )
            .unwrap();
            run_git_cmd(p, &["add", "-A"], &[]);
            run_git_cmd(p, &["commit", "-q", "-m", "init"], &[]);
        }

        let mut b_deleted = false;
        let mut c_renamed = false;
        let op_count = 1 + rng.pick(5);
        for _ in 0..op_count {
            match rng.pick(7) {
                0 if !unborn => {
                    fs::write(p.join("a.txt"), text_samples[rng.pick(text_samples.len())]).unwrap();
                }
                1 if !unborn && !b_deleted => {
                    run_git_cmd(p, &["rm", "-q", "-f", "b.txt"], &[]);
                    b_deleted = true;
                }
                2 if !unborn && !c_renamed => {
                    run_git_cmd(p, &["mv", "c.txt", "c_moved.txt"], &[]);
                    c_renamed = true;
                }
                3 => {
                    fs::write(
                        p.join("staged_new.txt"),
                        text_samples[rng.pick(text_samples.len())],
                    )
                    .unwrap();
                    run_git_cmd(p, &["add", "staged_new.txt"], &[]);
                }
                4 => {
                    let rel = ["u1.txt", "sub/u2.txt", "space name.txt"][rng.pick(3)];
                    fs::write(p.join(rel), text_samples[rng.pick(text_samples.len())]).unwrap();
                }
                5 => {
                    fs::write(p.join("sub/bin.dat"), [0_u8, 159, 146, 150, (seed as u8)]).unwrap();
                }
                _ => {
                    fs::write(p.join("empty.txt"), b"").unwrap();
                }
            }
        }

        let cwd = p.to_string_lossy().into_owned();
        let from_ref = if use_checkpoint {
            fs::write(
                p.join("cp_untracked.txt"),
                "captured in checkpoint\nline 2\n",
            )
            .unwrap();
            let cp = create_checkpoint("prop-conv", &cwd, "Turn 1")
                .await
                .unwrap();
            if rng.pick(2) == 1 {
                fs::write(
                    p.join("cp_untracked.txt"),
                    format!("captured in checkpoint\nedited-{seed}\n"),
                )
                .unwrap();
            }
            fs::write(p.join("after_cp.txt"), "new after cp\n").unwrap();
            Some(cp.snapshot_ref)
        } else {
            None
        };

        let idx_before = index_hash(p);
        let actual = structured_diff(&cwd, from_ref.as_deref(), None, "this_turn")
            .await
            .unwrap();
        let idx_after = index_hash(p);
        assert_eq!(
            idx_before, idx_after,
            "seed {seed}: structured_diff mutated .git/index"
        );
        let expected = oracle_structured_diff(p, from_ref.as_deref(), "this_turn").await;
        assert_eq!(actual, expected, "seed {seed}: structured_diff mismatch");
    }
}

#[tokio::test]
async fn bench_p7_structured_diff_vs_temp_index_baseline() {
    let dir = tempdir().unwrap();
    let p = dir.path();
    run_git_cmd(p, &["init", "-q"], &[]);
    run_git_cmd(p, &["config", "user.name", "bench"], &[]);
    run_git_cmd(p, &["config", "user.email", "bench@noexp.local"], &[]);

    for i in 0..300 {
        let sub = p.join(format!("pkg_{:02}", i % 15));
        fs::create_dir_all(&sub).unwrap();
        fs::write(
            sub.join(format!("mod_{i:03}.rs")),
            format!("pub fn f_{i}() -> usize {{ {i} }}\n"),
        )
        .unwrap();
    }
    run_git_cmd(p, &["add", "-A"], &[]);
    run_git_cmd(p, &["commit", "-q", "-m", "seed 300 files"], &[]);

    fs::write(
        p.join("pkg_00/mod_000.rs"),
        "pub fn f_0() -> usize { 42 }\n",
    )
    .unwrap();
    fs::write(p.join("pkg_03/new_helper.rs"), "pub const K: usize = 7;\n").unwrap();
    let cwd = p.to_string_lossy().into_owned();

    // Warmup
    let _ = legacy_temp_index_diff_raw(p, None);
    let _ = structured_diff(&cwd, None, None, "this_turn")
        .await
        .unwrap();

    let rounds = 15;
    let t0 = Instant::now();
    for _ in 0..rounds {
        let raw = legacy_temp_index_diff_raw(p, None);
        assert!(raw.contains("new_helper.rs"));
    }
    let baseline_ms = t0.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);

    let t1 = Instant::now();
    for _ in 0..rounds {
        let d = structured_diff(&cwd, None, None, "this_turn")
            .await
            .unwrap();
        assert_eq!(d.files.len(), 2);
    }
    let treatment_ms = t1.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);
    let speedup = baseline_ms / treatment_ms.max(0.001);

    eprintln!(
        "[VERIFY-THIS][P7-DIFF] 300-file repo structured_diff: baseline={baseline_ms:.2}ms (temp-index read-tree+add+write-tree+2x index sha256), treatment={treatment_ms:.2}ms (read-only git diff + ls-files), speedup={speedup:.2}x"
    );
    assert!(
        treatment_ms < baseline_ms,
        "expected structured_diff ({treatment_ms:.2}ms) to beat temp-index baseline ({baseline_ms:.2}ms)"
    );
}
