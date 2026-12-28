// 迁自 Jack-Lab-at-EIT/yuki-kit@d83244c289e7 的 test-perf（Apache-2.0），改用标准库排序和编码，接入 yuki_perf。
//! 比较完整排序和局部分区后排序，两者均输出最小的 32 个值。
//! 时间线只用于定位，最终对照不记录事件。
use std::{
    hint::black_box,
    num::NonZeroUsize,
    time::{Duration, Instant},
};
use yuki_perf::{Timer, compare};

const COUNT: usize = 32;

fn input() -> Vec<u64> {
    let mut x = black_box(37u64);
    (0..4096)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            x
        })
        .collect()
}

fn select(data: &[u64], direct: bool) -> Vec<u64> {
    let mut values = data.to_vec();
    if direct && values.len() > COUNT {
        // 下标 COUNT 左侧恰好有 COUNT 个元素，分区内仍需排序。
        let (smallest, _, _) = values.select_nth_unstable(COUNT);
        smallest.sort_unstable();
    } else {
        values.sort_unstable();
    }
    values.truncate(COUNT);
    values
}

struct Event {
    name: &'static str,
    start: Duration,
    end: Duration,
    elapsed: Duration,
}

struct Trace {
    origin: Instant,
    events: Vec<Event>,
}

fn stage<T>(trace: &mut Option<Trace>, name: &'static str, op: impl FnOnce() -> T) -> T {
    let Some(trace) = trace else { return op() };
    let timer = Timer::new();
    let start = trace.origin.elapsed();
    let result = {
        let _guard = timer.scope();
        op()
    };
    let end = trace.origin.elapsed();
    trace.events.push(Event {
        name,
        start,
        end,
        elapsed: timer.stats().total,
    });
    result
}

fn workflow(direct: bool, mut trace: Option<Trace>) -> Vec<u8> {
    let data = stage(&mut trace, "input", input);
    let values = stage(&mut trace, "select", || select(&data, direct));
    let out = stage(&mut trace, "encode", || {
        values.into_iter().flat_map(u64::to_le_bytes).collect()
    });
    if let Some(t) = trace {
        let wall = t.origin.elapsed();
        println!("direct={direct} wall={wall:?}");
        for e in t.events {
            println!(
                "  {:8} {:?} .. {:?}  {:?}  {:.1}%",
                e.name,
                e.start,
                e.end,
                e.elapsed,
                100. * e.elapsed.as_secs_f64() / wall.as_secs_f64().max(f64::MIN_POSITIVE)
            );
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let trace = || {
        Some(Trace {
            events: Vec::with_capacity(3),
            origin: Instant::now(),
        })
    };
    let data = input();
    let expected = select(&data, false);
    assert_eq!(expected.len(), COUNT);
    assert_eq!(expected, select(&data, true));
    assert_eq!(workflow(false, trace()), workflow(true, trace()));
    let n = NonZeroUsize::try_from(4)?;
    let selection = compare(
        n,
        || select(black_box(&data), false),
        || select(black_box(&data), true),
    );
    let full = compare(n, || workflow(false, None), || workflow(true, None));
    for (name, [a, b]) in [("select", selection), ("workflow", full)] {
        println!(
            "{name} median {:.1} -> {:.1} us, batch p95 {:.1} -> {:.1} us",
            a.median_ns / 1000.,
            b.median_ns / 1000.,
            a.p95_ns / 1000.,
            b.p95_ns / 1000.
        );
    }
    Ok(())
}
