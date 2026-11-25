//! The native guest's executor for requests the query client starts itself.
//!
//! The runtime keeps its own executor for application tasks; this one exists
//! so query, mutation, and sign-in requests have somewhere to run. Only the
//! native Wasm guest builds it.

use std::cell::RefCell;

use futures::executor::LocalPool;
use futures::executor::LocalSpawner;
use futures::task::LocalSpawnExt as _;
#[cfg(all(target_arch = "wasm32", feature = "native"))]
use leptoskit::guest;
#[cfg(all(test, not(all(target_arch = "wasm32", feature = "native"))))]
use tests::guest;

thread_local! {
	static POOL: RefCell<LocalPool> = RefCell::new(LocalPool::new());
	static SPAWNER: LocalSpawner = POOL.with_borrow(LocalPool::spawner);
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
struct Pool;

#[cfg(all(target_arch = "wasm32", feature = "native"))]
impl any_spawner::CustomExecutor for Pool {
	fn spawn(&self, task: any_spawner::PinnedFuture<()>) {
		self.spawn_local(task);
	}

	fn spawn_local(&self, task: any_spawner::PinnedLocalFuture<()>) {
		// Only fails once the pool is gone, when nothing runs any more.
		let _ = SPAWNER.with(|spawner| spawner.spawn_local(task));
	}

	fn poll_local(&self) {}
}

/// Installs the executor; the first call wins.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
pub fn start() {
	// Take the spawner now: tasks spawned while the pool runs can't borrow
	// it then.
	SPAWNER.with(|_| ());
	let _ = any_spawner::Executor::init_local_custom_executor(Pool);
}

/// Gives query tasks and the SDK's guest tasks their turn after a host wake.
/// The SDK's poll also settles the view.
pub fn poll() {
	POOL.with_borrow_mut(LocalPool::run_until_stalled);
	guest::poll();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
	use std::cell::Cell;
	use std::rc::Rc;

	use futures::channel::oneshot;

	use super::*;

	// The SDK guest module is Wasm-only. Model its separate executor and the
	// first poll that guest::spawn runs, with a reply that wakes only its task.
	pub(super) mod guest {
		use super::*;

		thread_local! {
			static SDK: RefCell<LocalPool> = RefCell::new(LocalPool::new());
		}

		pub fn spawn(work: impl Future<Output = ()> + 'static) {
			SDK.with_borrow(|pool| pool.spawner().spawn_local(work).unwrap());
			poll();
		}

		pub fn poll() {
			SDK.with_borrow_mut(LocalPool::run_until_stalled);
		}
	}

	#[test]
	fn a_plugin_reply_resumes_both_guest_and_query_tasks() {
		let (reply, wait) = oneshot::channel();
		let (query_reply, query_wait) = oneshot::channel();
		let sdk = Rc::new(Cell::new(0));
		let query = Rc::new(Cell::new(0));
		guest::spawn({
			let sdk = Rc::clone(&sdk);
			async move { sdk.set(wait.await.unwrap()) }
		});
		SPAWNER.with(|spawner| {
			let query = Rc::clone(&query);
			spawner
				.spawn_local(async move { query.set(query_wait.await.unwrap()) })
				.unwrap();
		});
		poll();
		assert_eq!((sdk.get(), query.get()), (0, 0));

		reply.send(7).unwrap();
		query_reply.send(9).unwrap();
		poll();
		assert_eq!((sdk.get(), query.get()), (7, 9));
	}
}
