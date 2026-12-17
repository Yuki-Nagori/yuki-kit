//! 每个场景用独立进程测量，避免峰值 RSS 混入其他场景。
use std::path::Path;
use std::time::Instant;
use yuki_xtask::{
    compile_database::{CompileCommand, read, write},
    tools::Staging,
};

fn main() -> yuki_xtask::Result {
    let mut args = std::env::args().skip(1);
    let first = args.next().ok_or("missing command count or publish")?;
    if first == "publish" {
        let input = args.next().ok_or("missing source database")?;
        let output = args.next().ok_or("missing destination database")?;
        let commands = read(Path::new(&input))?;
        write(Path::new(&output), &commands)?;
        assert_eq!(read(Path::new(&output))?, commands);
        return Ok(());
    }
    let count: usize = first.parse()?;
    let changed = match args.next().as_deref() {
        Some("same") => false,
        Some("changed") => true,
        _ => return Err("expected same or changed".into()),
    };
    if count == 0 {
        return Err("expected positive command count".into());
    }
    let root = Staging::create(&std::env::temp_dir(), "database-bench")?;
    let path = root.path().join("compile_commands.json");
    let mut commands: Vec<_> = (0..count)
        .map(|i| CompileCommand {
            directory: "/project/build".into(),
            file: format!("../src/module{i}.cpp").into(),
            arguments: None,
            command: Some(format!(
                "clang++ -std=c++20 -I../include -O2 -c ../src/module{i}.cpp"
            )),
            output: Some(format!("module{i}.o")),
        })
        .collect();
    write(&path, &commands)?;
    let mut times = Vec::with_capacity(100);
    for i in 0..100 {
        if changed {
            commands[count - 1].output = Some(format!("changed{}.o", i % 2));
        }
        let start = Instant::now();
        write(&path, &commands)?;
        times.push(start.elapsed().as_nanos());
    }
    times.sort_unstable();
    println!(
        "{count} changed={changed} bytes={} p50={}ns p95={}ns",
        path.metadata()?.len(),
        times[49],
        times[94]
    );
    Ok(())
}
