# Mermaid 图

` ```mermaid ` 代码块，光标移开就成了图（点进去又能改源码）。

## 流程图

```mermaid
graph TD
  A[打开文档] --> B{能解析吗}
  B -->|能| C[画成图]
  B -->|不能| D[退回显示源码]
  C --> E(结束)
  D --> E
```

## 从左到右

```mermaid
flowchart LR
  S((开始)) --> K{检查}
  K -.->|失败| R[重试]
  K ==>|通过| T[完成]
```