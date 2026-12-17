//! 单实例：第二个实例把文件路径转给已运行的实例后退出。

use std::io::BufRead;
use std::sync::atomic::Ordering;
use crate::persist::instance_port;
use crate::theme::fs;

/// 把路径转给已在运行的实例。成功（对端收下了）返回 true。
pub(crate) fn forward_to_running_instance(files: &[String]) -> bool {
    use std::io::Write;
    if files.is_empty() {
        return false;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], instance_port()));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(250))
    else {
        return false;
    };
    let body = format!("{}\n", files.join("\n"));
    s.write_all(body.as_bytes()).is_ok()
}

/// 主实例在这里等别人递路径。每个连接读到底，按行塞进共享队列，
/// 由 `render` 每帧取走（只有 render 能同时拿到 window 和 Context）。
///
/// 端口被占说明已经有实例在跑，本函数安静返回——那不是错误。
pub(crate) fn serve_instance_queue(queue: std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::BufRead;
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", instance_port())) else {
        return;
    };
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let reader = std::io::BufReader::new(conn);
            for line in reader.lines().map_while(Result::ok) {
                let p = line.trim().to_string();
                if !p.is_empty() {
                    queue.lock().unwrap().push(p);
                }
            }
        }
    });
}

/// 全局「待打开」队列。放全局而不是 MarkDocs 字段，是因为接收线程在
/// 窗口创建之前就起来了，那时还没有 entity 可以挂。
pub(crate) static INCOMING: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<Vec<String>>>> =
    std::sync::OnceLock::new();

pub(crate) fn incoming_queue() -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    INCOMING
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(Vec::new())))
        .clone()
}

/// 取走当前积压的路径（没有就返回空 Vec，开销只有一次加锁）
pub(crate) fn take_incoming() -> Vec<String> {
    let q = incoming_queue();
    let mut guard = q.lock().unwrap();
    std::mem::take(&mut *guard)
}

/// 队列里有没有待打开的文件。窗口最小化/锁屏时不会重绘，光靠 `render` 消费
/// 会让请求一直排队，所以另有一个轻量轮询负责「叫醒」窗口。
pub(crate) fn has_incoming() -> bool {
    !incoming_queue().lock().unwrap().is_empty()
}

