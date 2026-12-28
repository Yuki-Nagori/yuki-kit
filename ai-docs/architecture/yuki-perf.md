# yuki-perf · 通用性能测量

[返回架构总览](README.md) · [实现与测试](../../crates/yuki-perf/src/lib.rs) · [接入方式](consumer-integration.md)

计时库只依赖标准库。只在基准或示例中使用时，消费包可在 `[dev-dependencies]` 中声明 `yuki-perf.workspace = true`。场景、输入、输出格式和报告由消费方维护。

## 阶段计时

每个阶段持有一个 `Timer`，在入口用 `let _guard = timer.scope();` 保留守卫。绑定为 `_` 会立即析构。提前返回和 panic 展开会记录耗时，遗忘守卫和进程中止不会。关闭计时后跳过读钟和统计。

`stats()` 只包含已结束的样本，`take()` 需要独占借用并清零。嵌套计时包含子阶段，每个线程可单独计时并通过 `Stats::merge` 合并互不重复的样本。区间重叠时，累计时间可能超过程序运行时间。计数与时间分别饱和，空样本均值为 `None`。

## 短操作与对照

`Timer::batch` 在整批结束后一次计入调用数和总耗时。关闭计时仍执行操作，panic 时未完成的批次不计入。可与作用域样本合并计算均值。

`bench` 预热一批，再测 21 批。`compare` 先预热 A、B，首轮测 B、A，此后逐轮交换，返回顺序始终是 A、B。每批大小非零。结果为各批单次平均耗时的中位数和最近秩 P95，单位为纳秒，不能用来估计单次请求的尾延迟。调用方须提前验证结果、管理可变状态并对输入使用 `black_box`。工具消费输出，耗时包括输出析构。

在仓库根目录运行以下示例。时间线先核对两种算法的输出，再关闭事件记录，分别比较选择阶段和完整流程。CI 不设耗时门槛。

```sh
cargo run --locked --release -p yuki-perf --example timeline
cargo run --locked --release -p yuki-perf --example overhead
cargo run --locked --release -p yuki-perf --example contention
```
