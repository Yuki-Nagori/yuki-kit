//! 独立的离线协议基准。计数器只链接到本程序，不改变库或宿主的分配器。
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;
use yuki_agent_core::{Action, Limits, Turn};
use yuki_agent_providers::{Effort, Options, Tool, deepseek, openai};

struct Probe;
static CALLS: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOCATOR: Probe = Probe;

// SAFETY: 原子计数不分配内存，所有请求均由同一个系统分配器处理，不改变地址或布局。
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: 原样传入调用方保证有效的非零布局，直接返回系统分配结果。
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: 满足 GlobalAlloc 的布局前提，系统分配器负责清零。
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: 指针和原布局未改变，新大小由 GlobalAlloc 的调用方保证有效。
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: 指针来自同一系统分配器，调用方提供原始布局，释放后不再访问。
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn measure<T>(name: &str, mut f: impl FnMut() -> T) {
    for _ in 0..100 {
        black_box(f());
    }
    let mut ns = [0u128; 2000];
    let before = CALLS.load(Relaxed);
    for t in &mut ns {
        let start = Instant::now();
        black_box(f());
        *t = start.elapsed().as_nanos();
    }
    let calls = CALLS.load(Relaxed) - before;
    ns.sort_unstable();
    println!(
        "{name} p50={}ns p95={}ns alloc={}",
        ns[999],
        ns[1899],
        calls / ns.len()
    );
}

fn main() {
    let history = vec![("question".into(), "reply\n\"🌱\"".repeat(8)); 32];
    let opts = Options {
        effort: Effort::High,
        history: &history,
        ..Default::default()
    };
    let tool = || {
        Some(Tool {
            name: "lookup",
            description: "Lookup",
            parameters: r#"{"type":"object"}"#,
        })
    };
    let open = || {
        openai::encode("model", "query", tool(), None, opts)
            .unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"))
    };
    let deep = || {
        deepseek::encode("model", "query", tool(), None, opts)
            .unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"))
    };
    let now = Instant::now();
    let decode = |open: bool| {
        let mut turn = Turn::new(1, "query", Limits::default(), now)
            .unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"));
        let Some(Action::Sample { response, .. }) = turn.poll(now) else {
            panic!()
        };
        if open {
            let mut decoder = openai::Decoder::new(response);
            let bytes = concat!(
                "data: {\"type\":\"response.created\",\"response\":{\"id\":\"r\"}}\n\n",
                r#"data: {"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","role":"assistant","id":"m","status":"completed","content":[{"type":"output_text","text":"答案🌱"}]}]}}"#,
                "\n\n"
            );
            for part in bytes.as_bytes().chunks(7) {
                decoder
                    .push(&mut turn, part, now)
                    .unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"));
            }
            decoder
                .eof(&mut turn, now)
                .unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"));
        } else {
            deepseek::deliver(r#"{"object":"chat.completion","id":"r","choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":"答案🌱"}}]}"#.as_bytes(), &mut turn, response, now).unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"));
        }
        let Some(Action::Finished(end)) = turn.poll(now) else {
            panic!("缺少终态");
        };
        (turn, end)
    };
    if std::env::args().nth(1).as_deref() == Some("fixture") {
        for body in [open(), deep()] {
            println!(
                "{}",
                String::from_utf8(body).unwrap_or_else(|e| panic!("固定夹具失败：{e:?}"))
            );
        }
        for p in [true, false] {
            let (turn, end) = decode(p);
            assert_eq!(turn.text(), "答案🌱");
            println!("{end:?} {}", turn.text());
        }
        return;
    }
    measure("openai.encode", open);
    measure("deepseek.encode", deep);
    measure("openai.decode", || decode(true));
    measure("deepseek.decode", || decode(false));
    measure("history", || {
        yuki_agent_providers::exchange_bytes(black_box(&history[0]))
    });
}
