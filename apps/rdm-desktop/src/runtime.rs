use std::future::Future;

/// GPUI 事件线程之外的 Tokio 运行时。下载、解析和 HTTP 桥都走这里。
pub struct Runtime {
    inner: tokio::runtime::Runtime,
}

impl Runtime {
    pub fn new() -> Self {
        let inner = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("rdm-tokio")
            .build()
            .expect("failed to start the tokio runtime");
        Self { inner }
    }

    pub fn handle(&self) -> tokio::runtime::Handle {
        self.inner.handle().clone()
    }

    pub fn spawn<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.inner.handle().spawn(future)
    }

    pub fn spawn_blocking<F, R>(&self, function: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.inner.handle().spawn_blocking(function)
    }

    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.inner.block_on(future)
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}
