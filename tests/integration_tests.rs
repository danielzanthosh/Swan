use swan::driver::{check_source, run_source};

fn run_to_string(src: &str) -> Result<String, String> {
    let mut buf = Vec::new();
    run_source("test.swan", src, &mut buf)?;
    Ok(String::from_utf8(buf).expect("valid utf-8 output"))
}

#[test]
fn runs_target_factorial_program() {
    let src = include_str!("../examples/factorial.swan");
    let out = run_to_string(src).expect("factorial should succeed");
    assert_eq!(out.trim(), "120");
}

#[test]
fn runs_hello_with_interpolation_and_while() {
    let src = include_str!("../examples/hello.swan");
    let out = run_to_string(src).expect("hello should succeed");
    assert_eq!(out, "Hello, Swan!\nStep 1\nStep 2\nStep 3\n");
}

#[test]
fn tests_loops_break_continue_and_short_circuit() {
    let src = r#"fn side_effect() -> Bool {
    print("called")
    true
}

fn main() {
    if false && side_effect() {
        print("unreachable")
    }
    if true || side_effect() {
        print("short")
    }
    mut i := 0
    mut sum := 0
    while i < 10 {
        i += 1
        if i % 2 == 0 {
            continue
        }
        if i > 7 {
            break
        }
        sum += i
    }
    print(sum)
}
"#;
    let out = run_to_string(src).expect("program should succeed");
    assert_eq!(out, "short\n16\n");
}

#[test]
fn tests_if_else_as_expression() {
    let src = r#"fn classify(n: Int) -> String {
    if n < 0 {
        "negative"
    } else if n == 0 {
        "zero"
    } else {
        "positive"
    }
}

fn main() {
    print(classify(-5))
    print(classify(0))
    print(classify(42))
}
"#;
    let out = run_to_string(src).expect("if/else expr should succeed");
    assert_eq!(out, "negative\nzero\npositive\n");
}

#[test]
fn rejects_division_by_zero_at_runtime() {
    let src = "fn main() {\n    x := 10 / 0\n    print(x)\n}\n";
    let err = run_to_string(src).expect_err("should fail on divide by zero");
    assert!(err.contains("division by zero"));
}

#[test]
fn rejects_missing_return_path() {
    let src = r#"fn bad(flag: Bool) -> Int {
    if flag {
        return 1
    }
}

fn main() {
    print(bad(true))
}
"#;
    let err = check_source("bad.swan", src).expect_err("should fail typecheck");
    assert!(err.contains("mismatched return type"));
}

#[test]
fn runs_collections_ranges_for_and_loop() {
    let src = r#"fn main() {
    mut nums := [10, 20, 30]
    nums.push(40)
    nums[1] = 25
    print(nums.len())
    mut sum := 0
    for n in nums {
        sum += n
    }
    print(sum)
    mut rsum := 0
    for i in 1..=5 {
        rsum += i
    }
    print(rsum)
    pair := (42, "Swan")
    print(pair.0)
    print(pair.1)
    mut k := 0
    loop {
        k += 1
        if k == 3 {
            break
        }
    }
    print(k)
}
"#;
    let out = run_to_string(src).expect("collections/loops should succeed");
    assert_eq!(out, "4\n105\n15\n42\nSwan\n3\n");
}

#[test]
fn runs_struct_impl_enum_and_match() {
    let src = r#"struct User {
    name: String
    age: Int
}

impl User {
    fn greet(self) -> String {
        "Hello, \(self.name) (\(self.age))"
    }
}

enum Status {
    Pending
    Running
    Completed
    Failed(message: String)
}

fn describe(s: Status) -> String {
    match s {
        Status.Pending => "pending",
        Status.Running => "running",
        Status.Completed => "completed",
        Status.Failed(msg) => "failed: \(msg)",
    }
}

fn main() {
    mut u := User { name: "Ada", age: 30 }
    u.age += 1
    print(u.greet())
    print(describe(Status.Pending))
    print(describe(Status.Failed("timeout")))
}
"#;
    let out = run_to_string(src).expect("phase 4 program should succeed");
    assert_eq!(out, "Hello, Ada (31)\npending\nfailed: timeout\n");
}

#[test]
fn runs_closures_and_pipelines() {
    let src = r#"fn apply(x: Int, f: (Int) -> Int) -> Int {
    f(x)
}

fn add_n(x: Int, n: Int) -> Int {
    x + n
}

fn main() {
    offset := 10
    res := 5
        |> apply(x => x * 2)
        |> add_n(offset)
    assert(res == 20)
    print(res)
}
"#;
    let out = run_to_string(src).expect("closures and pipelines should succeed");
    assert_eq!(out, "20\n");
}

#[test]
fn panic_aborts_with_runtime_error() {
    let src = "fn main() {\n    panic(\"boom\")\n}\n";
    let err = run_to_string(src).expect_err("panic should fail");
    assert!(err.contains("panic: boom"));
}

#[test]
fn runs_generics_option_result_and_try_operator() {
    let src = r#"fn identity<T>(own x: T) -> T {
    x
}

fn safe_div(a: Int, b: Int) -> Result<Int, String> {
    if b == 0 {
        return Err("division by zero")
    }
    return Ok(a / b)
}

fn compute(a: Int, b: Int) -> Result<Int, String> {
    q := safe_div(a, b)?
    return Ok(q + 1)
}

fn find_positive(n: Int) -> Option<Int> {
    if n > 0 {
        return Some(n)
    }
    return None
}

fn main() {
    print(identity(42))
    print(identity("Swan"))
    r1 := match compute(10, 2) {
        Ok(v) => v,
        Err(_e) => -1,
    }
    r2 := match compute(10, 0) {
        Ok(v) => v,
        Err(_e) => -1,
    }
    print(r1)
    print(r2)
    o1 := match find_positive(7) {
        Some(v) => v,
        None => 0,
    }
    o2 := match find_positive(-3) {
        Some(v) => v,
        None => 0,
    }
    print(o1)
    print(o2)
}
"#;
    let out = run_to_string(src).expect("generics/option/result should succeed");
    assert_eq!(out, "42\nSwan\n6\n-1\n7\n0\n");
}

#[test]
fn runs_multi_file_import_and_enforces_pub() {
    let dir = std::env::temp_dir().join("swan_test_modules");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(
        dir.join("math.swan"),
        "pub fn square(x: Int) -> Int {\n    x * x\n}\n\nfn helper(x: Int) -> Int {\n    x + 1\n}\n",
    )
    .unwrap();
    let main_ok = dir.join("main_ok.swan");
    std::fs::write(
        &main_ok,
        "import math\n\nfn main() {\n    print(math.square(6))\n}\n",
    )
    .unwrap();
    let main_priv = dir.join("main_priv.swan");
    std::fs::write(
        &main_priv,
        "import math\n\nfn main() {\n    print(math.helper(6))\n}\n",
    )
    .unwrap();

    let mut out = Vec::new();
    swan::driver::run_file(&main_ok, &mut out).expect("pub import should succeed");
    assert_eq!(String::from_utf8(out).unwrap(), "36\n");

    let err = swan::driver::check_file(&main_priv).expect_err("private fn should fail");
    assert!(err.contains("private"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_use_after_move_end_to_end() {
    let src = r#"fn consume(own s: String) {
    print(s)
}

fn main() {
    s := "Swan"
    consume(s)
    print(s)
}
"#;
    let err = check_source("move_err.swan", src).expect_err("use after move should fail");
    assert!(err.contains("E0382"));
    assert!(err.contains("moved value"));
}

#[test]
fn runs_nested_loops_with_break_and_continue() {
    let src = r#"fn main() {
    mut total := 0
    mut i := 0
    while i < 4 {
        i += 1
        mut j := 0
        while j < 5 {
            j += 1
            if j == 2 {
                continue
            }
            if j == 4 {
                break
            }
            total += 1
        }
    }
    print(total)
}
"#;
    let out = run_to_string(src).expect("nested loops should succeed");
    assert_eq!(out, "8\n");
}

#[test]
fn swan_new_creates_pure_swan_project_and_tests_pass() {
    let dir = std::env::temp_dir().join("swan_new_test_ws");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let proj = swan::project::create_new_project("my_app", &dir).expect("create_new_project");
    assert!(proj.join("swan.toml").is_file());
    assert!(proj.join("src").join("main.swan").is_file());
    assert!(proj.join("tests").join("basic_test.swan").is_file());
    assert!(!proj.join("Cargo.toml").exists());

    let manifest = swan::project::load_manifest(&proj).unwrap();
    let mut out = Vec::new();
    swan::driver::run_file(&proj.join(&manifest.entry), &mut out)
        .expect("generated main.swan runs");
    assert_eq!(String::from_utf8(out).unwrap(), "Hello from my_app!\n");

    let test_files = swan::project::collect_test_files(&proj);
    assert_eq!(test_files.len(), 1);
    let results = swan::driver::run_test_file(&test_files[0]).expect("test file runs");
    assert_eq!(results.len(), 1);
    assert!(results[0].1.is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_runner_reports_invalid_signatures_and_isolates_failures() {
    let dir = std::env::temp_dir().join("swan_test_runner_cases");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let bad_sig = dir.join("bad_sig_test.swan");
    std::fs::write(
        &bad_sig,
        "fn test_with_arg(x: Int) {\n    assert(x > 0)\n}\n",
    )
    .unwrap();
    let err = swan::driver::run_test_file(&bad_sig).expect_err("invalid test signature");
    assert!(err.contains("must take 0 parameters"));

    let mixed = dir.join("mixed_test.swan");
    std::fs::write(
        &mixed,
        "fn test_fail() {\n    assert(1 == 2)\n}\n\nfn test_pass() {\n    assert(2 == 2)\n}\n",
    )
    .unwrap();
    let results = swan::driver::run_test_file(&mixed).expect("mixed test file runs");
    assert_eq!(results.len(), 2);
    assert!(results[0].1.is_err());
    assert!(results[1].1.is_ok());

    // Verify CLI exits non-zero on zero-test directory
    let empty_dir = dir.join("empty_proj");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let exe = env!("CARGO_BIN_EXE_swan");
    let status = std::process::Command::new(exe)
        .arg("test")
        .current_dir(&empty_dir)
        .status()
        .expect("run swan test");
    assert!(!status.success(), "zero tests must exit non-zero");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tests_swanc_and_swan_cargo_like_commands() {
    let dir = std::env::temp_dir().join("swan_cli_commands_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_exe = env!("CARGO_BIN_EXE_swan");
    let swanc_exe = env!("CARGO_BIN_EXE_swanc");

    // 1. Test swanc --version and --emit run
    let ver = std::process::Command::new(swanc_exe)
        .arg("--version")
        .output()
        .expect("swanc --version");
    assert!(ver.status.success());
    assert!(
        String::from_utf8_lossy(&ver.stdout)
            .contains(&format!("swanc {}", env!("CARGO_PKG_VERSION")))
    );

    let swan_ver = std::process::Command::new(swan_exe)
        .arg("--version")
        .output()
        .expect("swan --version");
    assert!(swan_ver.status.success());
    assert!(
        String::from_utf8_lossy(&swan_ver.stdout)
            .contains(&format!("swan {}", env!("CARGO_PKG_VERSION")))
    );

    let sample = dir.join("sample.swan");
    std::fs::write(&sample, "fn main() {\n    print(42)\n}\n").unwrap();
    let run_out = std::process::Command::new(swanc_exe)
        .args(["--emit", "run", sample.to_str().unwrap()])
        .output()
        .expect("swanc --emit run");
    assert!(run_out.status.success());
    assert_eq!(String::from_utf8_lossy(&run_out.stdout).trim(), "42");

    // 2. Test swan init, build, doc, fmt --check, clean
    let proj_dir = dir.join("init_proj");
    std::fs::create_dir_all(&proj_dir).unwrap();

    let init_st = std::process::Command::new(swan_exe)
        .arg("init")
        .current_dir(&proj_dir)
        .status()
        .expect("swan init");
    assert!(init_st.success());
    assert!(proj_dir.join("swan.toml").is_file());

    let build_st = std::process::Command::new(swan_exe)
        .args(["build", "--release"])
        .current_dir(&proj_dir)
        .status()
        .expect("swan build --release");
    assert!(build_st.success());
    let built_exe = if cfg!(windows) {
        proj_dir.join("build").join("release").join("init_proj.exe")
    } else {
        proj_dir.join("build").join("release").join("init_proj")
    };
    assert!(built_exe.is_file(), "native executable must be produced");
    let native_out = std::process::Command::new(&built_exe)
        .output()
        .expect("run built native binary");
    assert!(native_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&native_out.stdout).trim(),
        "Hello from init_proj!"
    );

    let doc_st = std::process::Command::new(swan_exe)
        .arg("doc")
        .current_dir(&proj_dir)
        .status()
        .expect("swan doc");
    assert!(doc_st.success());
    assert!(
        proj_dir
            .join("build")
            .join("doc")
            .join("index.md")
            .is_file()
    );

    let fmt_st = std::process::Command::new(swan_exe)
        .args(["fmt", "--check"])
        .current_dir(&proj_dir)
        .status()
        .expect("swan fmt --check");
    assert!(fmt_st.success());

    let clean_st = std::process::Command::new(swan_exe)
        .arg("clean")
        .current_dir(&proj_dir)
        .status()
        .expect("swan clean");
    assert!(clean_st.success());
    assert!(!proj_dir.join("build").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_mut_parameter_copy_back_and_rejects_immutable_arg() {
    let ok_src = r#"fn increment(mut n: Int) {
    n += 1
}

fn main() {
    mut count := 10
    increment(count)
    increment(count)
    print(count)
}
"#;
    let out = run_to_string(ok_src).expect("mut param should succeed");
    assert_eq!(out, "12\n");

    let bad_src = r#"fn increment(mut n: Int) {
    n += 1
}

fn main() {
    count := 10
    increment(count)
}
"#;
    let err =
        check_source("mut_err.swan", bad_src).expect_err("immutable arg to mut param must fail");
    assert!(err.contains("E0384"));
}

#[test]
fn native_executables_match_interpreter_output() {
    let dir = std::env::temp_dir().join("swan_native_equiv_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    for (name, path) in [
        ("factorial", "examples/factorial.swan"),
        ("structs_enums", "examples/structs_enums.swan"),
        (
            "collections_and_errors",
            "examples/collections_and_errors.swan",
        ),
    ] {
        let entry = std::path::Path::new(path);
        let mut interp_buf = Vec::new();
        swan::driver::run_file(entry, &mut interp_buf).expect("interpreter runs example");
        let interp_out = String::from_utf8(interp_buf).unwrap();

        let exe_path = if cfg!(windows) {
            dir.join(format!("{}.exe", name))
        } else {
            dir.join(name)
        };
        swan::codegen::compile_file_to_executable(entry, &exe_path, true)
            .expect("native compile succeeds");
        assert!(exe_path.is_file());

        let native_res = std::process::Command::new(&exe_path)
            .output()
            .expect("native exe executes");
        assert!(native_res.status.success());
        let native_out = String::from_utf8(native_res.stdout)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(
            native_out, interp_out,
            "native output must match interpreter for {}",
            name
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stdlib_works_in_both_interpreter_and_native_exe() {
    let dir = std::env::temp_dir().join("swan_stdlib_equiv_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let file_target = dir.join("note.txt");
    let file_str = file_target.to_string_lossy().replace('\\', "/");

    let src = format!(
        r#"
import std/math
import std/strings
import std/fs
import std/env

fn main() {{
    print(math.abs(-7))
    print(math.min(3, 9))
    print(math.max(3, 9))
    print(math.clamp(25, 0, 10))
    print(math.sqrt(25.0))

    t := strings.trim("  hi swan  ")
    print(t)
    print(strings.to_upper(t))
    print(strings.replace(t, "swan", "world"))
    parts := strings.split("x:y:z", ":")
    print(strings.join(parts, "|"))

    _w := fs.write_file("{f}", "swan-io-ok")
    print(fs.exists("{f}"))
    content := match fs.read_file("{f}") {{
        Ok(s) => s,
        Err(_e) => "err",
    }}
    print(content)

    missing := match env.var("SWAN_DEFINITELY_MISSING_VAR_12345") {{
        Some(v) => v,
        None => "none",
    }}
    print(missing)
}}
"#,
        f = file_str
    );

    let swan_src = dir.join("std_test.swan");
    std::fs::write(&swan_src, &src).unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs stdlib");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("std_test.exe")
    } else {
        dir.join("std_test")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, false)
        .expect("native compile stdlib succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native std_test runs");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert!(interp_out.contains("swan-io-ok"));
    assert!(interp_out.contains("none"));
    assert!(interp_out.contains("x|y|z"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hinted_none_return_in_native_codegen() {
    let dir = std::env::temp_dir().join("swan_none_return_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"fn maybe(flag: Bool) -> Option<Int> {
    if !flag {
        return None
    }
    Some(42)
}

fn main() {
    match maybe(false) {
        Some(v) => print(v),
        None => print("none"),
    }
    match maybe(true) {
        Some(v) => print(v),
        None => print("none"),
    }
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs hinted None");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("none_test.exe")
    } else {
        dir.join("none_test")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile hinted None succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "none\n42\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generics_closures_and_io_write_native_match_interpreter() {
    let dir = std::env::temp_dir().join("swan_gen_clos_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"import std/io

enum Choice<T> {
    Pick(T)
    Empty
}

fn id<T>(own x: T) -> T {
    x
}

fn first<T>(xs: [T]) -> T {
    xs[0]
}

fn apply(f: (Int) -> Int, x: Int) -> Int {
    f(x)
}

fn times_ten(n: Int) -> Int {
    n * 10
}

fn main() {
    io.write("res=")
    print(id(7))
    print(id("ok"))
    print(first([11, 22, 33]))
    c := Choice.Pick(55)
    match c {
        Choice.Pick(v) => print(v),
        Choice.Empty => print(0),
    }
    factor := 3
    mul := (x: Int) => x * factor
    print(apply(mul, 4))
    print(apply(times_ten, 6))
    print(5
        |> (n: Int) => n + 2)
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs generics+closures");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("gen_clos.exe")
    } else {
        dir.join("gen_clos")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile generics+closures succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "res=7\nok\n11\n55\n12\n60\n7\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn references_work_in_both_interpreter_and_native_exe() {
    let dir = std::env::temp_dir().join("swan_refs_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"struct Point {
    x: Int
    y: Int
}

fn bump(p: &mut Int) {
    *p += 5
}

fn read_x(p: &Point) -> Int {
    p.x
}

fn main() {
    mut a := 10
    r1 := &a
    print(*r1)
    r2 := &mut a
    *r2 = 20
    bump(r2)
    print(a)
    pt := Point { x: 7, y: 9 }
    pr := &pt
    print(read_x(pr))
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs references");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("refs_test.exe")
    } else {
        dir.join("refs_test")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile references succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "10\n25\n7\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generic_impl_traits_and_drop_work_in_both_interpreter_and_native_exe() {
    let dir = std::env::temp_dir().join("swan_traits_drop_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"struct Box<T> {
    val: T
}

impl Box<T> {
    fn get(self) -> T {
        self.val
    }
}

trait Show {
    fn show(self) -> String
}

struct Tag {
    name: String
}

impl Show for Tag {
    fn show(self) -> String {
        "tag:\(self.name)"
    }
}

struct Guard {
    label: String
}

impl Drop for Guard {
    fn drop(mut self) {
        print("drop:\(self.label)")
    }
}

fn main() {
    b := Box { val: 42 }
    print(b.get())
    t := Tag { name: "v1" }
    print(t.show())
    g1 := Guard { label: "first" }
    g2 := Guard { label: "second" }
    print("body")
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs traits+drop");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("traits_drop.exe")
    } else {
        dir.join("traits_drop")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile traits+drop succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "42\ntag:v1\nbody\ndrop:second\ndrop:first\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn std_time_and_sync_concurrency_work_in_both_interpreter_and_native_exe() {
    let dir = std::env::temp_dir().join("swan_time_sync_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"import std/time

import std/sync

fn main() {
    t0 := time.now_ms()
    time.sleep_ms(5)
    t1 := time.now_ms()
    print(t1 >= t0)
    base := 10
    h1 := sync.spawn(() => base + 5)
    h2 := sync.spawn(() => base * 3)
    print(sync.join(h1) + sync.join(h2))
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs time+sync");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("time_sync.exe")
    } else {
        dir.join("time_sync")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile time+sync succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "true\n45\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conversions_parsing_and_math_extras_work_in_both_interp_and_native() {
    let dir = std::env::temp_dir().join("swan_conv_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"import std/math

fn main() {
    a := 7 as Float
    b := 3.9 as Int
    c := 'A' as Int
    d := 66 as Char
    e := true as Int
    print(a)
    print(b)
    print(c)
    print(d)
    print(e)
    print(42.to_float())
    print(2.75.to_int())
    print(false.to_int())
    print(99.to_string())
    print(true.to_string())
    match "  -123 ".parse_int() {
        Some(n) => print(n),
        None => print(0),
    }
    match "bad".parse_int() {
        Some(n) => print(n),
        None => print(-1),
    }
    match "3.5".parse_float() {
        Some(f) => print(f),
        None => print(0.0),
    }
    print("".is_empty())
    print("abc".chars().len())
    mut xs := [10, 20]
    print(xs.is_empty())
    match xs.pop() {
        Some(v) => print(v),
        None => print(-1),
    }
    print(xs.len())
    print(math.sin(0.0))
    print(math.cos(0.0))
    r := math.rand_int(1, 10)
    print(r >= 1 && r <= 10)
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs conversions");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("conv_test.exe")
    } else {
        dir.join("conv_test")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile conversions succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(
        native_out,
        "7\n3\n65\nB\n1\n42\n2\n0\n99\ntrue\n-123\n-1\n3.5\ntrue\n3\nfalse\n20\n1\n0\n1\ntrue\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trait_bounds_enforced_and_monomorphized_in_native_and_interp() {
    let dir = std::env::temp_dir().join("swan_trait_bounds_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    std::fs::write(
        &swan_src,
        r#"trait Show {
    fn show(self) -> String
}

struct Item {
    name: String
}

impl Show for Item {
    fn show(self) -> String {
        "item:\(self.name)"
    }
}

fn print_shown<T: Show>(x: T) {
    print(x.show())
}

fn main() {
    it := Item { name: "bolt" }
    print_shown(it)
}
"#,
    )
    .unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs trait bounds");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("tb_test.exe")
    } else {
        dir.join("tb_test")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile trait bounds succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "item:bolt\n");

    let bad_src = r#"trait Show {
    fn show(self) -> String
}

struct Plain {
    x: Int
}

fn print_shown<T: Show>(x: T) {
    print(x.show())
}

fn main() {
    p := Plain { x: 1 }
    print_shown(p)
}
"#;
    let err = check_source("bad_bound.swan", bad_src).expect_err("missing trait impl must fail");
    assert!(err.contains("does not implement trait `Show`"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn std_collections_fs_env_process_and_net_work_in_both_interp_and_native() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let dir = std::env::temp_dir().join("swan_all_std_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let sub_dir = dir.join("sub");
    let tmp_file = sub_dir.join("data.txt");
    let sub_s = sub_dir.to_string_lossy().replace('\\', "/");
    let file_s = tmp_file.to_string_lossy().replace('\\', "/");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut buf = [0u8; 16];
                let n = conn.read(&mut buf).unwrap_or(0);
                if &buf[..n] == b"PING" {
                    let _ = conn.write_all(b"PONG");
                }
            }
        }
    });

    let quiet_cmd = if cfg!(windows) {
        "cmd /c exit 0"
    } else {
        "true"
    };
    let swan_src = dir.join("main.swan");
    let src = format!(
        r#"
import std/collections
import std/fs
import std/env
import std/process
import std/net

fn main() {{
    m := collections.map_new()
    collections.map_set(m, "b", 20)
    collections.map_set(m, "a", 10)
    print(collections.map_len(m))
    print(collections.map_has(m, "a"))
    match collections.map_get(m, "a") {{
        Some(v) => print(v),
        None => print(0),
    }}
    print(collections.map_keys(m).len())
    print(collections.map_remove(m, "b"))
    print(collections.map_len(m))

    match fs.create_dir("{sub}") {{
        Ok(_) => print("dir-ok"),
        Err(e) => print(e),
    }}
    match fs.write_file("{file}", "hi") {{
        Ok(_) => print("wr-ok"),
        Err(e) => print(e),
    }}
    print(fs.exists("{file}"))
    match fs.remove_file("{file}") {{
        Ok(_) => print("rm-ok"),
        Err(e) => print(e),
    }}
    print(fs.exists("{file}"))

    match env.current_dir() {{
        Ok(d) => print(d.len() > 0),
        Err(_) => print(false),
    }}
    match process.exec("{qcmd}") {{
        Ok(rc) => print(rc == 0),
        Err(_) => print(false),
    }}

    match net.tcp_connect("127.0.0.1", {port}) {{
        Ok(sock) => {{
            _w := net.tcp_write(sock, "PING")
            match net.tcp_read(sock, 16) {{
                Ok(resp) => print(resp),
                Err(e) => print(e),
            }}
            net.tcp_close(sock)
        }}
        Err(e) => print(e),
    }}
}}
"#,
        sub = sub_s,
        file = file_s,
        port = port,
        qcmd = quiet_cmd
    );
    std::fs::write(&swan_src, src).unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interpreter runs all std");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("all_std.exe")
    } else {
        dir.join("all_std")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, true)
        .expect("native compile all std succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    let _ = srv.join();
    assert_eq!(native_out, interp_out);
    assert_eq!(
        native_out,
        "2\ntrue\n10\n2\ntrue\n1\ndir-ok\nwr-ok\ntrue\nrm-ok\nfalse\ntrue\ntrue\nPONG\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn package_manager_add_remove_and_lockfile() {
    let dir = std::env::temp_dir().join("swan_pkg_mgr_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let proj = swan::project::create_new_project("my_pkg", &dir).unwrap();
    swan::project::add_dependency(&proj, "utils", "{ path = \"../utils\" }").unwrap();
    let m1 = swan::project::load_manifest(&proj).unwrap();
    assert_eq!(m1.dependencies.len(), 1);
    assert_eq!(m1.dependencies[0].name, "utils");
    let lock = std::fs::read_to_string(proj.join("swan.lock")).unwrap();
    assert!(lock.contains("name = \"utils\""));

    swan::project::remove_dependency(&proj, "utils").unwrap();
    let m2 = swan::project::load_manifest(&proj).unwrap();
    assert!(m2.dependencies.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn if_let_unsafe_async_and_array_iterators_match_native_and_interp() {
    let dir = std::env::temp_dir().join("swan_book_features_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    let src = r#"fn maybe_double(flag: Bool, n: Int) -> Option<Int> {
    if flag {
        Some(n * 2)
    } else {
        None
    }
}

fn main() {
    a := if let Some(v) = maybe_double(true, 21) {
        v
    } else {
        0
    }
    b := if let Some(v) = maybe_double(false, 21) {
        v
    } else {
        -1
    }
    print(a)
    print(b)
    u := unsafe {
        x := 10
        x + 32
    }
    print(u)
    base := 100
    fut := async {
        base + 23
    }
    print(await fut)
    nums := [1, 2, 3, 4, 5]
    evens := nums.filter(x => x % 2 == 0)
    doubled := evens.map(x => x * 10)
    total := doubled.reduce(0, (acc, x) => acc + x)
    has_big := nums.any(x => x > 4)
    all_pos := nums.all(x => x > 0)
    print(total)
    print(has_big)
    print(all_pos)
}
"#;
    std::fs::write(&swan_src, src).unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interp runs");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("book_feat.exe")
    } else {
        dir.join("book_feat")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, false)
        .expect("native compile succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "42\n-1\n42\n123\n60\ntrue\ntrue\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn smart_pointers_channels_mutex_and_tcp_server_match_native_and_interp() {
    let dir = std::env::temp_dir().join("swan_mem_sync_net_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let free_port = || {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    let make_src = |port: u16| {
        format!(
            r#"
import std/mem
import std/sync
import std/net

fn main() {{
    b := mem.box_new(10)
    print(mem.box_get(b))
    mem.box_set(b, 25)
    print(mem.box_get(b))
    mem.box_free(b)

    r1 := mem.rc_new(77)
    r2 := mem.rc_clone(r1)
    print(mem.rc_count(r1))
    print(mem.rc_get(r2))
    mem.rc_drop(r2)
    print(mem.rc_count(r1))
    mem.rc_drop(r1)

    ch := sync.chan_new()
    sync.chan_send(ch, 55)
    print(sync.chan_recv(ch))

    mu := sync.mutex_new(10)
    cur := sync.mutex_lock_get(mu)
    sync.mutex_set_unlock(mu, cur + 5)
    print(sync.mutex_lock_get(mu))
    sync.mutex_set_unlock(mu, 15)

    match net.tcp_listen("127.0.0.1", {port}) {{
        Ok(srv) => {{
            match net.tcp_connect("127.0.0.1", {port}) {{
                Ok(cli) => {{
                    match net.tcp_accept(srv) {{
                        Ok(peer) => {{
                            _ := net.tcp_write(cli, "HI")
                            match net.tcp_read(peer, 16) {{
                                Ok(msg) => print(msg),
                                Err(e) => print(e),
                            }}
                            net.tcp_close(peer)
                        }}
                        Err(e) => print(e),
                    }}
                    net.tcp_close(cli)
                }}
                Err(e) => print(e),
            }}
            net.tcp_close(srv)
        }}
        Err(e) => print(e),
    }}
}}
"#
        )
    };

    let p1 = free_port();
    let swan_src1 = dir.join("interp.swan");
    std::fs::write(&swan_src1, make_src(p1)).unwrap();
    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src1, &mut interp_buf).expect("interp runs");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let p2 = free_port();
    let swan_src2 = dir.join("native.swan");
    std::fs::write(&swan_src2, make_src(p2)).unwrap();
    let exe_path = if cfg!(windows) {
        dir.join("mem_sync_net.exe")
    } else {
        dir.join("mem_sync_net")
    };
    swan::codegen::compile_file_to_executable(&swan_src2, &exe_path, false)
        .expect("native compile succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "10\n25\n2\n77\n1\n55\n15\nHI\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wildcard_discard_empty_array_string_concat_and_threaded_interp_match_native() {
    let dir = std::env::temp_dir().join("swan_refinements_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    let src = r#"import std/sync

import std/time

fn helper() -> Int {
    7
}

fn main() {
    _ := helper()
    _ := helper()
    mut words: [String] := []
    words.push("Swan" + " " + "Lang")
    print(words[0])
    ch := sync.chan_new()
    h := sync.spawn(() => sync.chan_recv(ch) * 2)
    time.sleep_ms(20)
    sync.chan_send(ch, 21)
    print(sync.join(h))
}
"#;
    std::fs::write(&swan_src, src).unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interp runs");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("refinements.exe")
    } else {
        dir.join("refinements")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, false)
        .expect("native compile succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(native_out, "Swan Lang\n42\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tuple_destructuring_generic_map_and_set_match_native_and_interp() {
    let dir = std::env::temp_dir().join("swan_collections_gen_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let swan_src = dir.join("main.swan");
    let src = r#"fn pair() -> (Int, Int) {
    (10, 20)
}

fn main() {
    (a, mut b) := pair()
    b += 5
    print("\(a)-\(b)")
    (_, tag) := (999, "ok")
    print(tag)
    mut scores := {"alice": 100, "bob": 200}
    scores.set("alice", 150)
    print(scores.len())
    print(scores.has("bob"))
    if let Some(v) = scores.get("alice") {
        print(v)
    }
    print(scores.remove("bob"))
    print(scores.len())
    mut m2: Map<Int, String> := Map.new()
    m2.set(7, "seven")
    if let Some(w) = m2.get(7) {
        print(w)
    }
    mut nums := #{1, 2, 2, 3}
    print(nums.len())
    print(nums.insert(4))
    print(nums.insert(2))
    print(nums.has(3))
    print(nums.remove(1))
    print(nums.len())
    mut s2: Set<String> := Set.new()
    _ := s2.insert("hi")
    print(s2.has("hi"))
    s3 := Set.from(["x", "y", "x"])
    print(s3.len())
}
"#;
    std::fs::write(&swan_src, src).unwrap();

    let mut interp_buf = Vec::new();
    swan::driver::run_file(&swan_src, &mut interp_buf).expect("interp runs");
    let interp_out = String::from_utf8(interp_buf).unwrap();

    let exe_path = if cfg!(windows) {
        dir.join("coll_gen.exe")
    } else {
        dir.join("coll_gen")
    };
    swan::codegen::compile_file_to_executable(&swan_src, &exe_path, false)
        .expect("native compile succeeds");
    let native_res = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    assert!(native_res.status.success());
    let native_out = String::from_utf8(native_res.stdout)
        .unwrap()
        .replace("\r\n", "\n");

    assert_eq!(native_out, interp_out);
    assert_eq!(
        native_out,
        "10-25\nok\n2\ntrue\n150\ntrue\n1\nseven\n3\ntrue\nfalse\ntrue\ntrue\n3\ntrue\n2\n"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Regression tests for the 2026-12-13 independent evaluation findings.
// ---------------------------------------------------------------------------

#[test]
fn rejects_implicit_return_of_reference_to_local() {
    // CRIT-1: trailing-expression (implicit) return of &local must be E0515,
    // exactly like the explicit `return &x` form.
    let src = "fn make() -> &Int {\n    x := 42\n    &x\n}\n\nfn main() {\n    print(*make())\n}\n";
    let err =
        check_source("dangling.swan", src).expect_err("implicit return of &local must be rejected");
    assert!(err.contains("E0515"), "expected E0515 in: {err}");
    let err = run_to_string(src).expect_err("run must also reject &local return");
    assert!(err.contains("E0515"), "expected E0515 in: {err}");

    // Block-wrapped implicit return must be caught too.
    let src2 = "fn make() -> &Int {\n    x := 42\n    {\n        &x\n    }\n}\n\nfn main() {\n    print(*make())\n}\n";
    let err = check_source("dangling2.swan", src2)
        .expect_err("block-wrapped implicit return of &local must be rejected");
    assert!(err.contains("E0515"), "expected E0515 in: {err}");

    // Returning a reference to a parameter remains legal.
    let ok_src = "fn pass_ref(r: &Int) -> &Int {\n    r\n}\n\nfn main() {\n    v := 7\n    print(*pass_ref(&v))\n}\n";
    let out = run_to_string(ok_src).expect("returning param ref should succeed");
    assert_eq!(out, "7\n");
}

#[test]
fn check_rejects_missing_and_missigned_main() {
    // HIGH-2: `swan check` must enforce the same main rules as `swan run`.
    let err = check_source("nomain.swan", "fn foo() -> Int {\n    1\n}\n")
        .expect_err("check must reject missing main");
    assert!(err.contains("E0401"), "expected E0401 in: {err}");

    let err = check_source("badmain.swan", "fn main(n: Int) {\n    print(n)\n}\n")
        .expect_err("check must reject wrong main signature");
    assert!(err.contains("E0400"), "expected E0400 in: {err}");
}

#[test]
fn interp_traps_box_use_after_free_and_double_free() {
    // CRIT-3 (interpreter side): freed handles must trap, not silently read 0.
    let use_after_free = r#"import std/mem

fn main() {
    h := mem.box_new(99)
    mem.box_free(h)
    print(mem.box_get(h))
}
"#;
    let err = run_to_string(use_after_free).expect_err("box use-after-free must trap");
    assert!(err.contains("box"), "expected box handle error in: {err}");

    let double_free = r#"import std/mem

fn main() {
    h := mem.box_new(99)
    mem.box_free(h)
    mem.box_free(h)
    print("survived")
}
"#;
    let err = run_to_string(double_free).expect_err("box double-free must trap");
    assert!(err.contains("box"), "expected box handle error in: {err}");
}

fn compile_and_run_native(test_name: &str, src: &str) -> std::process::Output {
    let dir = std::env::temp_dir().join(format!("swan_regression_{test_name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let swan_path = dir.join("prog.swan");
    std::fs::write(&swan_path, src).unwrap();
    let exe_path = if cfg!(windows) {
        dir.join("prog.exe")
    } else {
        dir.join("prog")
    };
    swan::codegen::compile_file_to_executable(&swan_path, &exe_path, false)
        .expect("native compile succeeds");
    let out = std::process::Command::new(&exe_path)
        .output()
        .expect("native exe executes");
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn native_traps_on_integer_overflow() {
    // HIGH-1: native build must trap on overflow like the interpreter,
    // not silently wrap.
    let out = compile_and_run_native(
        "overflow",
        "fn main() {\n    print(9223372036854775807 + 1)\n}\n",
    );
    assert!(!out.status.success(), "native overflow must exit non-zero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("overflow"),
        "expected overflow in: {stderr}"
    );
}

#[test]
fn native_traps_on_box_double_free() {
    // CRIT-3 (native side): double-free must be a clean trap (non-zero exit,
    // diagnostic on stderr), not a heap-corruption abort.
    let src = r#"import std/mem

fn main() {
    h := mem.box_new(99)
    print(mem.box_get(h))
    mem.box_free(h)
    mem.box_free(h)
    print("survived")
}
"#;
    let out = compile_and_run_native("boxdoublefree", src);
    assert!(
        !out.status.success(),
        "native double-free must exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("box"),
        "expected box diagnostic in: {stderr}"
    );
}

#[test]
fn native_and_interp_agree_on_placeholder_printing() {
    // MED-1: composite values print the same placeholder in both engines.
    let src = r#"enum Status {
    Pending
    Done
}

struct P {
    x: Int
}

fn main() {
    print(Ok(42))
    print(Status.Done)
    print(P { x: 1 })
}
"#;
    let interp = run_to_string(src).expect("interp runs");
    assert_eq!(interp, "<enum>\n<enum>\n<struct>\n");
    let native = compile_and_run_native("placeholders", src);
    assert!(native.status.success());
    let native_out = String::from_utf8(native.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(native_out, interp);
}

#[test]
fn native_and_interp_agree_on_collection_and_range_printing() {
    // Map/Set/Range values print the same contents in both engines.
    let src = r#"enum Status {
    Pending
    Done
}

struct P {
    x: Int
}

fn main() {
    print(Ok(42))
    print(Status.Done)
    print(P { x: 1 })
    print({1: 2, 3: 4})
    print(#{1, 2, 2, 3})
    print(0..3)
    print(0..=3)
}
"#;
    let out = fn_parity("collection_range_printing", src);
    assert_eq!(
        out,
        "<enum>\n<enum>\n<struct>\n{1: 2, 3: 4}\n#{1, 2, 3}\n0..3\n0..=3\n"
    );
}

#[test]
fn native_stdout_is_byte_exact_no_crlf_translation() {
    // MED-3 (Windows): generated C must put stdout in binary mode so
    // embedded \n is not translated to \r\n.
    let out = compile_and_run_native(
        "crlf",
        "fn main() {\n    print(\"a\\nb\")\n    print(\"c\")\n}\n",
    );
    assert!(out.status.success());
    assert_eq!(out.stdout, b"a\nb\nc\n".to_vec());
}

#[test]
fn deep_recursion_within_limit_succeeds_and_beyond_limit_errors_gracefully() {
    // CRIT-2: the interpreter runs on a large-stack thread, so ordinary
    // deep recursion succeeds and depth beyond the guard is a graceful
    // Swan error, never a host stack-overflow crash.
    // NOTE: in debug builds the tree-walking interpreter is roughly
    // quadratic in call depth (frame lookups/drops), so use a depth that
    // stays fast there; release builds handle much deeper recursion.
    let ok_depth = if cfg!(debug_assertions) { 2000 } else { 5000 };
    let ok_src = format!(
        "fn count(n: Int) -> Int {{\n    if n == 0 {{\n        0\n    }} else {{\n        count(n - 1)\n    }}\n}}\n\nfn main() {{\n    print(count({}))\n}}\n",
        ok_depth
    );
    let out = run_to_string(&ok_src).expect("deep recursion within limit should succeed");
    assert_eq!(out, "0\n");

    #[cfg(not(debug_assertions))]
    {
        let deep_src = "fn count(n: Int) -> Int {\n    if n == 0 {\n        0\n    } else {\n        count(n - 1)\n    }\n}\n\nfn main() {\n    print(count(100000))\n}\n";
        let err = run_to_string(deep_src).expect_err("depth beyond guard must error gracefully");
        assert!(
            err.contains("maximum recursion depth"),
            "expected recursion-depth error in: {err}"
        );
    }
}

fn fn_parity(test_name: &str, src: &str) -> String {
    let interp_out = run_to_string(src).expect("interpreter run should succeed");
    let native = compile_and_run_native(test_name, src);
    assert!(
        native.status.success(),
        "native run failed: {}",
        String::from_utf8_lossy(&native.stderr)
    );
    let native_out = String::from_utf8(native.stdout).expect("native output utf-8");
    assert_eq!(native_out, interp_out, "interp/native output mismatch");
    interp_out
}

#[test]
fn fn_keyword_required_everywhere() {
    // Top-level function without `fn` is rejected with a focused diagnostic.
    let err = check_source("t.swan", "main() { print(1) }")
        .expect_err("bare top-level declaration must be rejected");
    assert!(err.contains("expected `fn`"), "got: {err}");

    // impl method without `fn` is rejected.
    let err = check_source(
        "t.swan",
        "struct P { x: Int }\nimpl P { get(self) -> Int { self.x } }\nfn main() { print(P { x: 1 }.get()) }",
    )
    .expect_err("bare impl method must be rejected");
    assert!(err.contains("expected `fn`"), "got: {err}");

    // trait signature without `fn` is rejected.
    let err = check_source(
        "t.swan",
        "trait T { show(self) -> Int }\nstruct P { x: Int }\nimpl T for P { fn show(self) -> Int { self.x } }\nfn main() { print(P { x: 1 }.show()) }",
    )
    .expect_err("bare trait signature must be rejected");
    assert!(err.contains("expected `fn`"), "got: {err}");
}

#[test]
fn nested_fn_basic_recursion_and_siblings_match_native() {
    let out = fn_parity(
        "nested_basic",
        "fn fact(n: Int) -> Int {\n    fn go(k: Int, acc: Int) -> Int {\n        if k <= 1 { acc } else { go(k - 1, acc * k) }\n    }\n    go(n, 1)\n}\nfn main() { print(fact(6)) }",
    );
    assert_eq!(out, "720\n");

    // Earlier sibling and top-level functions are callable from a nested fn.
    let out = fn_parity(
        "nested_sibling",
        "fn base() -> Int { 100 }\nfn main() {\n    fn one() -> Int { base() + 1 }\n    fn two() -> Int { one() + 1 }\n    print(two())\n}",
    );
    assert_eq!(out, "102\n");

    // Nested fn inside a nested fn (depth 2), self-recursive at each level.
    let out = fn_parity(
        "nested_depth2",
        "fn main() {\n    fn outer(n: Int) -> Int {\n        fn inner(k: Int) -> Int { if k <= 0 { 0 } else { inner(k - 1) + 1 } }\n        inner(n)\n    }\n    print(outer(5))\n}",
    );
    assert_eq!(out, "5\n");
}

#[test]
fn nested_fn_shadowing_and_first_class_use() {
    // A nested fn shadows a top-level fn in its block.
    let out = fn_parity(
        "nested_shadow",
        "fn val() -> Int { 1 }\nfn main() {\n    fn val() -> Int { 2 }\n    print(val())\n}",
    );
    assert_eq!(out, "2\n");

    // Nested fn name is a function value usable by higher-order functions.
    let out = fn_parity(
        "nested_value",
        "fn apply(f: (Int) -> Int, x: Int) -> Int { f(x) }\nfn main() {\n    fn inc(n: Int) -> Int { n + 1 }\n    print(apply(inc, 41))\n}",
    );
    assert_eq!(out, "42\n");
}

#[test]
fn nested_fn_param_modes_and_generics_match_native() {
    let out = fn_parity(
        "nested_modes",
        "fn main() {\n    fn bump(mut x: Int) -> Int { x += 1; x }\n    fn shout(own s: String) -> String { \"\\(s)!\" }\n    mut v := 41\n    print(bump(v))\n    print(shout(\"go\"))\n}",
    );
    assert_eq!(out, "42\ngo!\n");

    let out = fn_parity(
        "nested_generic",
        "fn main() {\n    fn id<T>(own v: T) -> T { v }\n    print(id(7))\n    print(id(\"hi\"))\n}",
    );
    assert_eq!(out, "7\nhi\n");
}

#[test]
fn nested_fn_inside_impl_method_matches_native() {
    let out = fn_parity(
        "nested_method",
        "struct Acc { base: Int }\nimpl Acc {\n    fn total(self, n: Int) -> Int {\n        fn add(a: Int, b: Int) -> Int { a + b }\n        add(self.base, n)\n    }\n}\nfn main() { print(Acc { base: 40 }.total(2)) }",
    );
    assert_eq!(out, "42\n");
}

#[test]
fn nested_fn_capture_is_rejected_e0205() {
    // Capturing an enclosing local.
    let err = check_source(
        "t.swan",
        "fn main() {\n    x := 5\n    fn get() -> Int { x }\n    print(get())\n}",
    )
    .expect_err("capture of enclosing local must be rejected");
    assert!(err.contains("E0205"), "got: {err}");

    // Capturing an enclosing parameter.
    let err = check_source(
        "t.swan",
        "fn outer(p: Int) -> Int {\n    fn get() -> Int { p }\n    get()\n}\nfn main() { print(outer(3)) }",
    )
    .expect_err("capture of enclosing parameter must be rejected");
    assert!(err.contains("E0205"), "got: {err}");

    // Closures, by contrast, still capture enclosing locals.
    let out =
        run_to_string("fn main() {\n    x := 3\n    f := (n: Int) => n + x\n    print(f(4))\n}")
            .expect("closure capture should succeed");
    assert_eq!(out, "7\n");

    // A closure inside a nested fn may capture the nested fn's own parameter.
    let out = fn_parity(
        "nested_closure",
        "fn main() {\n    fn inner(a: Int) -> Int { g := (n: Int) => n + a; g(1) }\n    print(inner(10))\n}",
    );
    assert_eq!(out, "11\n");
}

#[test]
fn nested_fn_scoping_rules() {
    // Use before declaration in the same block.
    let err = check_source(
        "t.swan",
        "fn main() { print(later())\n    fn later() -> Int { 1 } }",
    )
    .expect_err("use before declaration must be rejected");
    assert!(err.contains("E0200"), "got: {err}");

    // No mutual recursion between siblings (later sibling not yet visible).
    let err = check_source(
        "t.swan",
        "fn main() {\n    fn a() -> Int { b() }\n    fn b() -> Int { 2 }\n    print(a())\n}",
    )
    .expect_err("forward sibling reference must be rejected");
    assert!(err.contains("E0200"), "got: {err}");

    // Visibility ends at the end of the enclosing block.
    let err = check_source(
        "t.swan",
        "fn main() {\n    if true { fn hidden() -> Int { 1 } print(hidden()) }\n    print(hidden())\n}",
    )
    .expect_err("use after enclosing block must be rejected");
    assert!(err.contains("E0200"), "got: {err}");

    // Duplicate declaration in the same scope.
    let err = check_source(
        "t.swan",
        "fn main() {\n    fn dup() -> Int { 1 }\n    fn dup() -> Int { 2 }\n    print(dup())\n}",
    )
    .expect_err("same-scope redeclaration must be rejected");
    assert!(err.contains("E0201"), "got: {err}");
}

#[test]
fn nested_fn_loop_and_ownership_barriers() {
    // break inside a nested fn does not refer to the enclosing loop.
    let err = check_source(
        "t.swan",
        "fn main() {\n    loop { fn f() { break } f() }\n}",
    )
    .expect_err("break across nested fn boundary must be rejected");
    assert!(err.contains("E0202"), "got: {err}");

    // Returning a reference to a nested fn's local is still E0515.
    let err = check_source(
        "t.swan",
        "fn outer() -> &Int {\n    fn inner() -> &Int { v := 42; &v }\n    inner()\n}\nfn main() { print(*outer()) }",
    )
    .expect_err("dangling reference from nested fn must be rejected");
    assert!(err.contains("E0515"), "got: {err}");
}

#[test]
fn nested_fn_rejected_by_llvm_backend() {
    let dir = std::env::temp_dir().join("swan_nested_llvm_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(
        &path,
        "fn main() {\n    fn helper() -> Int { 1 }\n    print(helper())\n}\n",
    )
    .unwrap();
    let err = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect_err("LLVM backend must reject nested functions explicitly");
    assert!(err.contains("nested functions"), "got: {err}");
}

#[test]
fn llvm_emits_string_equality_via_strcmp() {
    let dir = std::env::temp_dir().join("swan_llvm_str_eq_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(
        &path,
        "fn main() {\n    mut s := \"hello\"\n    mut t := \"hello\"\n    print(s == t)\n}\n",
    )
    .unwrap();
    let ir = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect("LLVM IR should emit for string equality");
    assert!(ir.contains("declare i32 @strcmp(ptr, ptr)"), "got: {ir}");
    assert!(ir.contains("call i32 @strcmp"), "got: {ir}");
    assert!(ir.contains("icmp eq i32"), "got: {ir}");
}

#[test]
fn llvm_short_circuits_logical_and() {
    // RHS (division by zero) must not be emitted/executed when LHS is false.
    let dir = std::env::temp_dir().join("swan_llvm_short_circuit_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(
        &path,
        "fn main() {\n    if false && (1 / 0 == 0) {\n        print(\"bad\")\n    } else {\n        print(\"ok\")\n    }\n}\n",
    )
    .unwrap();
    let ir = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect("LLVM IR should emit for short-circuit and");
    assert!(ir.contains("label %sc_rhs"), "got: {ir}");
    assert!(ir.contains("label %sc_false"), "got: {ir}");
    assert!(ir.contains("label %sc_merge"), "got: {ir}");
    // The division-by-zero RHS lives inside the guarded sc_rhs block, only
    // reached when the left-hand side is true (short-circuit semantics).
    let rhs_start = ir.find("sc_rhs_0:").expect("sc_rhs block label");
    let rhs_end = ir.find("sc_true_2:").expect("sc_true block label");
    assert!(
        rhs_start < rhs_end,
        "sc_rhs block must precede sc_true: {ir}"
    );
    assert!(
        ir[rhs_start..rhs_end].contains("sdiv i64 1, 0"),
        "division-by-zero RHS must be inside sc_rhs: {ir}"
    );
}

#[test]
fn llvm_emits_float_compound_assignment() {
    let dir = std::env::temp_dir().join("swan_llvm_float_assign_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(
        &path,
        "fn main() {\n    mut x := 0.0\n    x += 1.5\n    x += 2.5\n    print(x)\n}\n",
    )
    .unwrap();
    let ir = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect("LLVM IR should emit for float compound assignment");
    assert!(ir.contains("fadd double"), "got: {ir}");
    assert!(ir.contains("store double"), "got: {ir}");
    assert!(
        !ir.contains("sdiv i64"),
        "float assignment must not use integer sdiv: {ir}"
    );
}

#[test]
fn llvm_emits_char_and_unit_printing() {
    let dir = std::env::temp_dir().join("swan_llvm_char_unit_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(&path, "fn main() {\n    print('a')\n    print(())\n}\n").unwrap();
    let ir = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect("LLVM IR should emit for char and unit printing");
    assert!(ir.contains("@.fmt_char"), "got: {ir}");
    assert!(ir.contains("trunc i64"), "got: {ir}");
    assert!(ir.contains("@.str_unit"), "got: {ir}");
}

#[test]
fn llvm_rejects_array_printing_with_clear_error() {
    let dir = std::env::temp_dir().join("swan_llvm_array_reject_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(&path, "fn main() {\n    print([1, 2])\n}\n").unwrap();
    let err = swan::llvm::compile_file_to_llvm_ir(&path)
        .expect_err("LLVM backend must reject array literals explicitly");
    assert!(err.contains("array literals"), "got: {err}");
}

#[test]
fn map_new_type_inference_on_assignment() {
    let src = r#"fn main() {
    mut m: Map<String, Int> := Map.new()
    m = Map.new()
    m.set("hello", 42)
    match m.get("hello") {
        Some(v) => print(v)
        None => print(0)
    }
}"#;
    let out = run_to_string(src).expect("Map.new assignment should typecheck and run");
    assert_eq!(out.trim(), "42");
}

#[test]
fn set_new_type_inference_on_assignment() {
    let src = r#"fn main() {
    mut s: Set<Int> := Set.new()
    s = Set.new()
    s.insert(1)
    s.insert(2)
    print(s.len())
}"#;
    let out = run_to_string(src).expect("Set.new assignment should typecheck and run");
    assert_eq!(out.trim(), "2");
}

#[test]
fn map_new_assignment_without_annotation_rejected() {
    let src = r#"fn main() {
    mut m := Map.new()
    m.set("hello", 42)
}"#;
    let err = check_source("bad.swan", src).expect_err("Map.new without type hint should fail");
    assert!(err.contains("cannot infer types"), "got: {err}");
}

#[test]
fn set_new_assignment_without_annotation_rejected() {
    let src = r#"fn main() {
    mut s := Set.new()
    s.insert(1)
}"#;
    let err = check_source("bad.swan", src).expect_err("Set.new without type hint should fail");
    assert!(err.contains("cannot infer element type"), "got: {err}");
}

#[test]
fn deref_assignment_through_mut_ref() {
    let src = r#"fn main() {
    mut a := 10
    r2 := &mut a
    *r2 = 20
    print(a)
}"#;
    let out = run_to_string(src).expect("deref assignment should work");
    assert_eq!(out.trim(), "20");
}

#[test]
fn deref_assignment_map_new_inference() {
    let src = r#"fn main() {
    mut m: Map<String, Int> := Map.new()
    m.set("before", 1)
    r2 := &mut m
    *r2 = Map.new()
    match m.get("before") {
        Some(_) => print(0)
        None => print(1)
    }
}"#;
    let out = run_to_string(src).expect("deref assignment with Map.new inference should work");
    assert_eq!(out.trim(), "1");
}

#[test]
fn char_type_checks_and_prints() {
    let src = "fn main() {\n    c := 'A' as Char\n    print(c)\n}\n";
    let out = run_to_string(src).expect("char should succeed");
    assert_eq!(out.trim(), "A");
}

#[test]
fn process_exit_is_never_and_non_returning() {
    let src = "import std/process\n\nfn main() {\n    process.exit(0)\n}\n";
    assert!(check_source("test.swan", src).is_ok());
}

// ---------------------------------------------------------------------------
// Module syntax (slash-separated import paths) tests.
// ---------------------------------------------------------------------------

#[test]
fn stdlib_imports_use_slash_syntax() {
    let src = r#"import std/math
import std/strings

fn main() {
    print(math.sqrt(25.0) as Int)
    print(strings.trim("  Swan  "))
}
"#;
    let out = run_to_string(src).expect("stdlib slash imports should run");
    assert_eq!(out, "5\nSwan\n");
}

#[test]
fn import_alias_works() {
    let dir = std::env::temp_dir().join("swan_alias_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("utils")).unwrap();
    std::fs::write(
        dir.join("utils").join("math.swan"),
        "pub fn square(x: Int) -> Int { x * x }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.swan"),
        "import utils/math as m\n\nfn main() {\n    print(m.square(6))\n}\n",
    )
    .unwrap();
    let mut out = Vec::new();
    swan::driver::run_file(&dir.join("main.swan"), &mut out).expect("import alias should run");
    assert_eq!(String::from_utf8(out).unwrap(), "36\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_local_module_imports() {
    let dir = std::env::temp_dir().join("swan_nested_module_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("utils").join("sub")).unwrap();
    std::fs::write(
        dir.join("utils").join("sub").join("math.swan"),
        "pub fn square(x: Int) -> Int { x * x }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.swan"),
        "import utils/sub/math\n\nfn main() {\n    print(math.square(7))\n}\n",
    )
    .unwrap();
    let mut out = Vec::new();
    swan::driver::run_file(&dir.join("main.swan"), &mut out)
        .expect("nested local import should run");
    assert_eq!(String::from_utf8(out).unwrap(), "49\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn member_access_preserved_after_import() {
    let src = r#"import std/math

struct Point {
    x: Int
    y: Int
}

fn main() {
    p := Point { x: 3, y: 4 }
    print(p.x)
    print(math.sqrt(25.0) as Int)
}
"#;
    let out = run_to_string(src).expect("member access after import should work");
    assert_eq!(out, "3\n5\n");
}

#[test]
fn division_operator_preserved_outside_imports() {
    let src = r#"import std/math

fn main() {
    print(10 / 2)
    print(10 / 4)
    print(7 / 2)
}
"#;
    let out = run_to_string(src).expect("division should work");
    assert_eq!(out, "5\n2\n3\n");
}

#[test]
fn comments_containing_slashes() {
    let src = r#"import std/math
// http://example.com is just a comment
/* https://example.org is a block comment */
fn main() {
    print(math.sqrt(25.0) as Int)
}
"#;
    let out = run_to_string(src).expect("comments with slashes should run");
    assert_eq!(out, "5\n");
}

#[test]
fn missing_std_module_rejected() {
    let dir = std::env::temp_dir().join("swan_missing_std_module_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(&path, "import std/nonexistent\n\nfn main() {\n}\n").unwrap();
    let err = swan::driver::check_file(&path).expect_err("missing std module should fail");
    assert!(err.contains("unknown standard library module"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_local_module_rejected() {
    let dir = std::env::temp_dir().join("swan_missing_local_module_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.swan");
    std::fs::write(&path, "import utils/nonexistent\n\nfn main() {\n}\n").unwrap();
    let err = swan::driver::check_file(&path).expect_err("missing local module should fail");
    assert!(err.contains("cannot load module"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn circular_imports_detected() {
    let dir = std::env::temp_dir().join("swan_circular_import_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.swan"),
        "import b\n\npub fn foo() -> Int { 1 }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.swan"),
        "import a\n\npub fn bar() -> Int { 2 }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.swan"),
        "import a\n\nfn main() {\n    print(a.foo())\n}\n",
    )
    .unwrap();
    let err =
        swan::driver::check_file(&dir.join("main.swan")).expect_err("circular import should fail");
    assert!(err.contains("circular import"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_imports_rejected() {
    let src = "import std/math\nimport std/math\n\nfn main() {\n}\n";
    let err = check_source("t.swan", src).expect_err("duplicate import should fail");
    assert!(err.contains("cannot redeclare"));
}

#[test]
fn malformed_import_paths_rejected() {
    let err = check_source("t.swan", "import std/\n\nfn main() {\n}\n")
        .expect_err("trailing slash should be rejected");
    assert!(err.contains("expected module segment after `/`"));

    let err = check_source("t.swan", "import /math\n\nfn main() {\n}\n")
        .expect_err("leading slash should be rejected");
    assert!(err.contains("expected module name after `import`"));

    let err = check_source("t.swan", "import\n\nfn main() {\n}\n")
        .expect_err("empty import should be rejected");
    assert!(err.contains("expected module name after `import`"));
}

#[test]
fn rejects_deeply_nested_expressions_gracefully() {
    let dir = std::env::temp_dir().join("swan_depth_boundary_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let deep_parens = dir.join("deep_parens.swan");
    std::fs::write(
        &deep_parens,
        format!(
            "fn main() {{ print({}1{}) }}",
            "(".repeat(200),
            ")".repeat(200)
        ),
    )
    .unwrap();
    let swan_exe = env!("CARGO_BIN_EXE_swan");
    let out = std::process::Command::new(swan_exe)
        .arg("check")
        .arg(&deep_parens)
        .output()
        .expect("swan check deep parens");
    assert!(
        !out.status.success(),
        "deeply nested input should be rejected"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("maximum nesting depth exceeded"),
        "expected depth diagnostic, got: {}",
        stderr
    );

    let deep_chain = dir.join("deep_chain.swan");
    std::fs::write(
        &deep_chain,
        format!("fn main() {{ print({}) }}", vec!["1"; 200].join("+")),
    )
    .unwrap();
    let out = std::process::Command::new(swan_exe)
        .arg("check")
        .arg(&deep_chain)
        .output()
        .expect("swan check deep chain");
    assert!(
        !out.status.success(),
        "deeply chained input should be rejected"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("maximum nesting depth exceeded"),
        "expected depth diagnostic, got: {}",
        stderr
    );

    let _ = std::fs::remove_dir_all(&dir);
}
