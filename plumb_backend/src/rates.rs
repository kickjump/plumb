//! One per-caller allowance for RPC and custom HTTP routes.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::LazyLock;
use std::time::Duration;

use leptoskit::auth::SignedIn;
use leptoskit::rpc::server::MemoryStore;
use leptoskit::rpc::server::Rate;
use leptoskit::rpc::server::RateLimit;
use leptoskit::rpc::server::RateStore;

const ANONYMOUS: Rate = Rate::per_minute(120);
const SIGNED_IN: Rate = Rate::per_minute(600);

pub(crate) static APP_RATES: LazyLock<AppRates> = LazyLock::new(AppRates::default);

#[derive(Clone, Default)]
pub(crate) struct AppRates(Arc<MemoryStore>);

impl AppRates {
	pub(crate) fn rpc(&self) -> RateLimit {
		RateLimit::new()
			.anonymous(ANONYMOUS)
			.signed_in(SIGNED_IN)
			.store(self.clone())
	}

	pub(crate) async fn http(
		&self,
		signed_in: Option<&SignedIn>,
		address: Option<IpAddr>,
	) -> leptoskit_rpc::Result<()> {
		// Match the SDK's caller keys so switching routes cannot replenish the allowance.
		let (key, rate) = match (signed_in, address.map(|ip| ip.to_canonical())) {
			(Some(session), _) => (format!("caller:{}", session.session), SIGNED_IN),
			(None, Some(IpAddr::V4(ip))) => (format!("address:{ip}"), ANONYMOUS),
			(None, Some(IpAddr::V6(ip))) => {
				let [a, b, c, d, ..] = ip.segments();
				(format!("address:{a:x}:{b:x}:{c:x}:{d:x}::/64"), ANONYMOUS)
			}
			(None, None) => ("address:unknown".to_owned(), ANONYMOUS),
		};
		self.hit(&key, rate)
			.await
			.map_err(leptoskit_rpc::Error::rate_limited)
	}
}

impl RateStore for AppRates {
	fn hit<'a>(
		&'a self,
		key: &'a str,
		rate: Rate,
	) -> Pin<Box<dyn Future<Output = Result<(), Duration>> + Send + 'a>> {
		self.0.hit(key, rate)
	}
}
