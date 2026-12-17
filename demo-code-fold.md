# 代码块：语言标签与折叠

每个代码块顶上多了一条标签条：左边是语言名（点它换语言），右边是折叠角标。

```rust
use std::collections::HashMap;

fn main() {
    let mut map: HashMap<&str, i32> = HashMap::new();
    map.insert("a", 1);
    for (k, v) in &map {
        println!("{k} = {v}");
    }
}
```

JSON 这种 `Lang` 认不出的语言也会原样记住：标签显示 `json`，写回文件还是 ```` ```json ````。

```json
{
  "name": "MarkDocs",
  "stack": ["rust", "gpui"],
  "year": 2026
}
```

折叠之后只剩一条标签条，标题里带上行数，点一下就展开。