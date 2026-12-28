# 性能基准

一套脚本、四个档位，同一台机器上跑出来的数字才可比。

```powershell
cargo run -p markdocs-core --release --example latency                     # 30k 字符，出表
cargo run -p markdocs-core --release --example latency -- --scale 300k     # 30 万字符
cargo run -p markdocs-core --release --example latency -- --scale 1m       # 100 万字符
cargo run -p markdocs-core --release --example latency -- --scale 10m      # 1000 万字符
cargo run -p markdocs-core --release --example latency -- --gate           # CI 门禁（300k 档）
```

三条路径的含义：**打开** = 解析 + 组装文档模型；**保存** = 整篇序列化回 Markdown；
**导出** = 整篇生成 HTML。全部是整篇操作，不含渲染。

## 实测（i7-12700 / 32 GB / Windows，release）

| 档位 | 字符 | 块 | 打开 p50 | 保存 p50 | 导出 p50 | 打开峰值内存 |
| --- | --- | --- | --- | --- | --- | --- |
| 30k | 3.0 万 | 1,108 | 0.8 ms | <0.1 ms | 0.2 ms | — |
| 300k | 30 万 | 10,908 | 7.5 ms | 0.5 ms | 2.8 ms | — |
| 1m | 100 万 | 36,066 | 24.7 ms | 1.7 ms | 9.1 ms | — |
| 10m | 1000 万 | 356,918 | 252 ms | 18 ms | 93 ms | 461 MB |

p99 与 p50 差不到 10%，说明热路径没有偶发尖峰（无锁竞争、无按需同步 IO）。
语料是标题/中文段落/列表/代码块/表格/引用混排，比真实文档更密集，偏坏情况。

## 关于 1 GB 单文档

**当前架构做不到，这不是阈值问题。** 文档模型是整篇驻留的：每个块持有剥掉标记的文本、
样式区间和源文本，10 MB 文档实测占 461 MB（约 46 倍放大）。按同一系数外推，
1 GB 文档需要 **20 GB 以上内存**，打开耗时也在 25 秒量级——普通桌面机直接 OOM。

要点：

- 47 倍不是浪费，是「纯文本 + 样式区间 + 源文本」三份并存的必然结果，省掉任一份
  都会牺牲渲染或保存保真。
- 真要支持 1 GB，必须改成按需加载（分片解析 + 窗口化排版 + 落盘索引），
  这是架构级改造，不做在 0.3.x。
- 因此对外引用数字请用 10 MB 档：1000 万字符的中文长文，打开 252 ms、保存 18 ms、
  导出 93 ms。这个规模已经覆盖长篇小说、技术手册单册的量级。
