//! The native guest's executor for requests the query client starts itself.
//!
//! The runtime keeps its own executor for application tasks; this one exists
//! so query, mutation, and sign-in requests have somewhere to run. Only the
//! native Wasm guest builds it.

use std::cell::Cell;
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
	static QUEUED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
struct Pool;

#[cfg(all(target_arch = "wasm32", feature = "native"))]
impl any_spawner::CustomExecutor for Pool {
	fn spawn(&self, task: any_spawner::PinnedFuture<()>) {
		self.spawn_local(task);
	}

	fn spawn_local(&self, task: any_spawner::PinnedLocalFuture<()>) {
		enqueue(task);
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

fn enqueue(task: impl Future<Output = ()> + 'static) {
	// Only fails once the pool is gone, when nothing runs any more.
	if SPAWNER.with(|spawner| spawner.spawn_local(task)).is_ok() {
		QUEUED.set(true);
	}
}

/// Gives query tasks and the SDK's guest tasks their turn after a host wake.
/// The SDK also settles the view, which can enqueue the first work for a screen.
pub fn poll() {
	loop {
		POOL.with_borrow_mut(LocalPool::run_until_stalled);
		QUEUED.set(false);
		guest::poll();
		if !QUEUED.get() {
			break;
		}
	}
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
		enqueue({
			let query = Rc::clone(&query);
			async move { query.set(query_wait.await.unwrap()) }
		});
		poll();
		assert_eq!((sdk.get(), query.get()), (0, 0));

		reply.send(7).unwrap();
		query_reply.send(9).unwrap();
		poll();
		assert_eq!((sdk.get(), query.get()), (7, 9));
	}

	#[test]
	fn work_started_by_the_sdk_turn_does_not_need_an_extra_host_wake() {
		let (reply, wait) = oneshot::channel::<()>();
		let submitted = Rc::new(Cell::new(false));
		guest::spawn({
			let submitted = Rc::clone(&submitted);
			async move {
				wait.await.unwrap();
				enqueue(async move { submitted.set(true) });
			}
		});
		poll();
		assert!(!submitted.get());
		reply.send(()).unwrap();
		poll();
		assert!(submitted.get());
	}
}
