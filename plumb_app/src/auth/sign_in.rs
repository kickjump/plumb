//! The sign-in screen: an email address, then the code emailed to it. The
//! same two steps sign up an address that has no account yet, so there's no
//! separate sign-up screen. An account with two-step verification turned on
//! gets a third step: a passkey, a code from its authenticator app, or a
//! recovery code.
//!
//! A passkey signs in on its own: from the button, or, in a browser that
//! offers them, from the email field's suggestions as soon as the screen
//! opens. Each provider the server set up gets a "Continue with …" button,
//! and, when the server lets wallets sign in, each Solana wallet app in the
//! browser gets a "Sign in with …" button. Native apps answer `unsupported`
//! to passkeys and providers for now, and the screen says so only when the
//! person asked; it shows no wallet buttons where there are no wallet apps.

use std::time::Duration;

use leptoskit::auth::ErrorResponse;
use leptoskit::auth::Factor;
use leptoskit::auth::ProviderInfo;
use leptoskit::auth::ProviderOutcome;
use leptoskit::auth::PublicSession;
use leptoskit::auth::StartProvider;
use leptoskit::auth::WalletSettings;
use leptoskit::auth::client::EmailCode;
use leptoskit::auth::client::PasskeyMode;
use leptoskit::auth::client::SecondFactorPrompt;
use leptoskit::auth::client::SignInStep;
use leptoskit::auth::client::WalletApp;
use leptoskit::auth::client::cancel_passkey_sign_in;
use leptoskit::auth::client::complete_sign_in;
use leptoskit::auth::client::complete_sign_in_with_passkey;
use leptoskit::auth::client::continue_provider_sign_up;
use leptoskit::auth::client::passkey_sign_in;
use leptoskit::auth::client::provider_outcome;
use leptoskit::auth::client::send_code;
use leptoskit::auth::client::sign_in_with_provider;
use leptoskit::auth::client::sign_out_mutation;
use leptoskit::auth::client::use_auth;
use leptoskit::auth::client::use_providers;
use leptoskit::auth::client::use_wallet_settings;
use leptoskit::auth::client::verify_code;
use leptoskit::auth::client::wallet_apps;
use leptoskit::auth::client::wallet_sign_in;
use leptoskit::prelude::*;
use leptoskit::query::ErrorArgs;
use leptoskit::query::MutateCallbacks;
use leptoskit::query::MutationHandle;
use leptoskit::query::QueryHandle;
use leptoskit::query::QueryObserverOptions;
use leptoskit::query::SuccessArgs;
use leptoskit::query::use_mutation;
use leptoskit::query::use_query_with;
use leptoskit::reactive::Effect;
use leptoskit::reactive::Get;
use leptoskit::reactive::GetUntracked;
use leptoskit::reactive::RwSignal;
use leptoskit::reactive::Set;
use leptoskit::reactive::Update;

use super::security::field;
use super::security::primary;
use super::security::secondary;
use crate::routes::Navigation;
use crate::routes::Route;
use crate::ui::theme::classes;
use crate::ui::theme::color;

fn quiet() -> String {
	classes(&["py-3 text-sm font-semibold", color::INK_2.text])
}
fn hint_style() -> String {
	classes(&["text-sm leading-5", color::INK_2.text])
}

// Passkey sign-in is offered only when the server is configured for WebAuthn.
const PASSKEY_SIGN_IN_ENABLED: bool = false;

/// The sign-in screen's state. It's `Copy`, so handlers capture it freely.
#[derive(Clone, Copy)]
pub struct SignIn {
	email: RwSignal<String>,
	code: RwSignal<String>,
	/// The address the last code went to. The screen asks for the code once
	/// it's set.
	sent_to: RwSignal<Option<String>>,
	/// The code from the authenticator app, or a recovery code.
	factor_code: RwSignal<String>,
	/// The second step, once the emailed code asked for one.
	second: RwSignal<Option<SecondFactorPrompt>>,
	/// What's wrong with what was typed, found before anything is sent.
	problem: RwSignal<Option<String>>,
	/// Seconds until the server takes another attempt, after `rate_limited`.
	wait: RwSignal<u64>,
	/// The server refused a rate-limited attempt and this host has no timer to
	/// count down with, so the screen offers a manual retry and keeps the
	/// server's message.
	manual: RwSignal<bool>,
	/// Identifies the current countdown, so starting over or a newer refusal
	/// stops an older wait task instead of letting it decrement the new one.
	countdown: RwSignal<u64>,
	/// How a third-party sign-in that just came back ended.
	outcome: RwSignal<Option<ProviderOutcome>>,
	/// Whether the person pressed the passkey button, so its failure is worth
	/// saying. The autofill request fails quietly.
	asked_for_passkey: RwSignal<bool>,
	/// Whether the screen has mounted in the browser or a native app. Until
	/// then it says it's checking, so a page rendered on the server matches
	/// the browser's first render, however quickly the session arrives.
	mounted: RwSignal<bool>,
	session: QueryHandle<Option<PublicSession>, ErrorResponse>,
	send: MutationHandle<String, (), ErrorResponse>,
	verify: MutationHandle<EmailCode, SignInStep, ErrorResponse>,
	finish: MutationHandle<String, PublicSession, ErrorResponse>,
	passkey: MutationHandle<PasskeyMode, PublicSession, ErrorResponse>,
	passkey_second: MutationHandle<(), PublicSession, ErrorResponse>,
	providers: QueryHandle<Vec<ProviderInfo>, ErrorResponse>,
	provider: MutationHandle<StartProvider, (), ErrorResponse>,
	separately: MutationHandle<(), PublicSession, ErrorResponse>,
	sign_out: MutationHandle<(), (), ErrorResponse>,
	wallet_settings: QueryHandle<WalletSettings, ErrorResponse>,
	wallet_apps: QueryHandle<Vec<WalletApp>, ErrorResponse>,
	wallet: MutationHandle<String, SignInStep, ErrorResponse>,
}

impl SignIn {
	/// Creates the state in the current reactive owner, which needs a
	/// `QueryClient`.
	pub fn new() -> Self {
		let mounted = RwSignal::new(false);
		let outcome = RwSignal::new(None);
		let passkey = use_mutation(passkey_sign_in());
		let second = RwSignal::new(None);
		// Runs on mount in the browser and in a native guest. It skips server
		// rendering, so the first HTML matches the browser's first render, and
		// uses `new_isomorphic` because a native guest builds without the
		// `effects` feature that `Effect::new` needs. On mount, the screen
		// reads how a provider sign-in ended, and offers saved passkeys in
		// the email field's suggestions, where the browser can.
		Effect::new_isomorphic(move |_| {
			if leptoskit::query::is_server() {
				return;
			}

			mounted.set(true);
			show_outcome(outcome, second);
			if PASSKEY_SIGN_IN_ENABLED {
				passkey.mutate(PasskeyMode::Autofill);
			}
		});

		let wallet_settings = use_wallet_settings();
		// The wallet apps are asked for only when wallets may sign in.
		let wallets_sign_in = move || {
			wallet_settings
				.data()
				.is_some_and(|settings| settings.sign_in)
		};

		Self {
			email: RwSignal::new(String::new()),
			code: RwSignal::new(String::new()),
			sent_to: RwSignal::new(None),
			factor_code: RwSignal::new(String::new()),
			second,
			problem: RwSignal::new(None),
			wait: RwSignal::new(0),
			manual: RwSignal::new(false),
			countdown: RwSignal::new(0),
			outcome,
			asked_for_passkey: RwSignal::new(false),
			mounted,
			session: use_auth(),
			send: use_mutation(send_code()),
			verify: use_mutation(verify_code()),
			finish: use_mutation(complete_sign_in()),
			passkey,
			passkey_second: use_mutation(complete_sign_in_with_passkey()),
			providers: use_providers(),
			provider: use_mutation(sign_in_with_provider()),
			separately: use_mutation(continue_provider_sign_up()),
			sign_out: use_mutation(sign_out_mutation()),
			wallet_settings,
			wallet_apps: use_query_with(
				wallet_apps(),
				|| (),
				QueryObserverOptions::default().with_enabled(wallets_sign_in),
			),
			wallet: use_mutation(wallet_sign_in()),
		}
	}

	/// The current session, or `None` while signed out or still checking.
	pub fn session(&self) -> Option<PublicSession> {
		// Account observers can still read their enabled predicate during teardown.
		self.mounted
			.try_get()
			.unwrap_or(false)
			.then(|| self.session.data().flatten())
			.flatten()
	}

	/// Whether someone is signed in.
	pub fn is_signed_in(&self) -> bool {
		self.session().is_some()
	}

	/// Signs out of this device.
	pub fn sign_out(&self) {
		self.sign_out.mutate(());
	}

	/// Whether signing out is under way.
	pub fn is_signing_out(&self) -> bool {
		self.sign_out.is_pending()
	}

	/// The whole screen: a card with the step the person is on.
	pub fn screen(&self) -> Element {
		let session = self.mounted.get().then(|| self.session.data()).flatten();

		let step = match session {
			Some(Some(_)) => self.signed_in(),
			Some(None) => {
				match (self.second.get(), self.sent_to.get(), self.outcome.get()) {
					(Some(prompt), ..) => self.second_step(&prompt),
					(None, Some(email), _) => self.code_step(&email),
					(None, None, Some(ProviderOutcome::EmailInUse)) => self.email_in_use(),
					(None, None, _) => self.email_step(),
				}
			}
			None => {
				match self.session.error().filter(|_| self.mounted.get()) {
					Some(error) => self.unreachable(&error),
					None => Status("Checking whether you're signed in…").class(color::INK_2.text),
				}
			}
		};

		View()
			.test_id("plumb-auth")
			.class(classes(&[
				"min-h-screen items-center justify-center px-4 py-6",
				color::PAPER.bg,
				color::INK.text,
			]))
			.child(
				View()
					.test_id("plumb-auth-card")
					.class(classes(&[
						"w-full max-w-[420px] gap-4 rounded-xl border p-5",
						color::SURFACE.bg,
						color::LINE.border,
					]))
					.child(
						View()
							.class("flex-row items-center justify-between")
							.child(
								Text("Plumb")
									.class("text-lg font-bold text-[#945000] dark:text-[#FFB650]"),
							)
							.children(leptoskit::reactive::use_context::<Navigation>().map(
								|navigation| {
									Button("Back to globe")
										.on_press(move || navigation.navigate(Route::Home))
										.class(quiet())
								},
							)),
					)
					.child(Heading(1, "Sign in").class("text-2xl font-bold"))
					.child(step),
			)
	}

	/// Step one: the address to send a code to.
	fn email_step(&self) -> Element {
		let this = *self;
		let email = self.email;
		let sending = self.send.is_pending();

		let label = match self.wait.get() {
			0 if sending => "Sending a code…".to_owned(),
			0 => "Email me a code".to_owned(),
			seconds => format!("Try again in {seconds} s"),
		};

		View()
			.class("gap-3")
			.child(
				Text("We’ll email you a sign-in code. New to Plumb? This creates your account.")
					.class(hint_style()),
			)
			.child(Text("Email address").class("text-sm font-semibold"))
			.child(
				TextInput()
					.id("sign-in-email")
					.aria_label("Email address")
					.aria_required(true)
					// Offers saved passkeys in the field's suggestions.
					.autocomplete(if PASSKEY_SIGN_IN_ENABLED {
						"username webauthn"
					} else {
						"username"
					})
					.placeholder("you@example.com")
					.value(email.get_untracked())
					.on_change(move |text| email.set(text.to_owned()))
					.class(field()),
			)
			.children(self.message(self.send.error()))
			.children(self.came_back())
			.child(
				Button(label)
					.enabled(!sending && self.wait.get() == 0)
					.aria_busy(sending)
					.on_press(move || this.send_code())
					.class(primary()),
			)
			.child(self.other_ways())
	}

	/// Signing in without email: a passkey, or a provider's account.
	fn other_ways(&self) -> Element {
		let this = *self;
		let signing_in = self.passkey.is_pending() && self.asked_for_passkey.get();
		let mut ways = View().class("gap-2");
		if PASSKEY_SIGN_IN_ENABLED {
			ways = ways
				.child(
					Button(if signing_in {
						"Waiting for your passkey…"
					} else {
						"Sign in with a passkey"
					})
					.enabled(!signing_in)
					.aria_busy(signing_in)
					.on_press(move || this.sign_in_with_passkey())
					.class(secondary()),
				)
				.children(
					self.passkey
						.error()
						.filter(|_| self.asked_for_passkey.get())
						.map(|error| {
							Alert(passkey_problem(&error))
								.class(classes(&["text-sm", color::BREAKS.text]))
						}),
				);
		}

		for provider in self.providers.data().unwrap_or_default() {
			let id = provider.id.clone();
			ways = ways.child(
				Button(format!("Continue with {}", provider.name))
					.enabled(!self.provider.is_pending())
					.on_press(move || this.continue_with(&id))
					.class(secondary()),
			);
		}

		let wallets_sign_in = self
			.wallet_settings
			.data()
			.is_some_and(|settings| settings.sign_in);

		if wallets_sign_in {
			for app in self.wallet_apps.data().unwrap_or_default() {
				let name = app.name.clone();
				let signing = self.wallet.is_pending();
				ways = ways.child(
					Button(if signing {
						"Waiting for your wallet…".to_owned()
					} else {
						format!("Sign in with {}", app.name)
					})
					.enabled(!signing)
					.aria_busy(signing)
					.on_press(move || this.sign_in_with_wallet(&name))
					.class(secondary()),
				);
			}
		}

		ways.children(self.provider.error().map(|error| {
			Alert(passkey_problem(&error)).class(classes(&["text-sm", color::BREAKS.text]))
		}))
		.children(self.wallet.error().map(|error| {
			Alert(wallet_problem(&error)).class(classes(&["text-sm", color::BREAKS.text]))
		}))
	}

	fn sign_in_with_wallet(&self, wallet: &str) {
		cancel_passkey_sign_in();
		let this = *self;
		self.wallet.mutate_with(
			wallet.to_owned(),
			MutateCallbacks::new().on_success(move |args: SuccessArgs<SignInStep, String, ()>| {
				if let SignInStep::SecondFactor(prompt) = args.data {
					this.second.set(Some(prompt));
				}
			}),
		);
	}

	/// What a provider sign-in that came back with a problem says.
	fn came_back(&self) -> Option<Element> {
		match self.outcome.get()? {
			ProviderOutcome::Failed(code) => {
				Some(
					Alert(provider_failure(&code)).class(classes(&["text-sm", color::BREAKS.text])),
				)
			}
			_ => None,
		}
	}

	/// The provider's address is another account's: sign in to that one, or
	/// make a separate account.
	fn email_in_use(&self) -> Element {
		let this = *self;
		let creating = self.separately.is_pending();

		View()
			.class("gap-3")
			.child(
				Status(
					"An account with that email address already exists. Sign in to it with your \
					 email to connect this sign-in from its security settings, or continue with a \
					 separate account.",
				)
				.class(hint_style()),
			)
			.children(self.separately.error().map(|error| {
				Alert(sentence(&error.message)).class(classes(&["text-sm", color::BREAKS.text]))
			}))
			.child(
				Button("Sign in with my email")
					.on_press(move || this.outcome.set(None))
					.class(primary()),
			)
			.child(
				Button(if creating {
					"Creating…"
				} else {
					"Continue with a separate account"
				})
				.enabled(!creating)
				.aria_busy(creating)
				.on_press(move || this.separately.mutate(()))
				.class(secondary()),
			)
	}

	/// Step two: the code from the email.
	fn code_step(&self, email: &str) -> Element {
		let this = *self;
		let code = self.code;
		let verifying = self.verify.is_pending();

		let label = match self.wait.get() {
			0 if verifying => "Signing in…".to_owned(),
			0 => "Sign in".to_owned(),
			seconds => format!("Try again in {seconds} s"),
		};

		View()
			.class("gap-3")
			.child(
				Status(format!(
					"Check {email} for a code. It works for 10 minutes."
				))
				.class(hint_style()),
			)
			.child(Text("Code").class("text-sm font-semibold"))
			.child(
				TextInput()
					.id("sign-in-code")
					.aria_label("Code")
					.aria_required(true)
					.placeholder("ABCD-EFGH")
					.value(code.get_untracked())
					.on_change(move |text| code.set(text.to_owned()))
					.class(field()),
			)
			.children(self.message(self.verify.error().or_else(|| self.send.error())))
			.child(
				Button(label)
					.enabled(!verifying && self.wait.get() == 0)
					.aria_busy(verifying)
					.on_press(move || this.verify_code())
					.class(primary()),
			)
			.child(
				View()
					.class("gap-1")
					.child(
						Button("Send a new code")
							.enabled(!self.send.is_pending() && self.wait.get() == 0)
							.on_press(move || this.send_code())
							.class(quiet()),
					)
					.child(
						Button("Use a different address")
							.on_press(move || this.start_over())
							.class(quiet()),
					),
			)
	}

	/// Step three, for an account with two-step verification: a code from
	/// the authenticator app, or a recovery code.
	fn second_step(&self, prompt: &SecondFactorPrompt) -> Element {
		let this = *self;
		let code = self.factor_code;
		let finishing = self.finish.is_pending();

		let label = match self.wait.get() {
			0 if finishing => "Checking…".to_owned(),
			0 => "Continue".to_owned(),
			seconds => format!("Try again in {seconds} s"),
		};

		let passkey = prompt.factors.contains(&Factor::Passkey);
		let using_passkey = self.passkey_second.is_pending();
		let hint = if !prompt.factors.contains(&Factor::Totp) {
			"Use your passkey, or enter one of your recovery codes."
		} else if prompt.factors.contains(&Factor::RecoveryCode) {
			"Enter the 6-digit code from your authenticator app. Lost your phone? Enter one of \
			 your recovery codes instead."
		} else {
			"Enter the 6-digit code from your authenticator app."
		};

		View()
			.class("gap-3")
			.child(Status(hint).class(hint_style()))
			.child(Text("Code").class("text-sm font-semibold"))
			.child(
				TextInput()
					.id("sign-in-second-factor")
					.aria_label("Authenticator or recovery code")
					.aria_required(true)
					.placeholder("123456")
					.value(code.get_untracked())
					.on_change(move |text| code.set(text.to_owned()))
					.class(field()),
			)
			.children(self.message(self.finish.error()))
			.child(
				Button(label)
					.enabled(!finishing && self.wait.get() == 0)
					.aria_busy(finishing)
					.on_press(move || this.complete())
					.class(primary()),
			)
			.children(passkey.then(|| {
				Button(if using_passkey {
					"Waiting for your passkey…"
				} else {
					"Use a passkey"
				})
				.enabled(!using_passkey)
				.aria_busy(using_passkey)
				.on_press(move || this.complete_with_passkey())
				.class(secondary())
			}))
			.children(self.passkey_second.error().map(|error| {
				Alert(passkey_problem(&error)).class(classes(&["text-sm", color::BREAKS.text]))
			}))
			.child(
				Button("Start again")
					.on_press(move || this.start_over())
					.class(quiet()),
			)
	}

	/// What a signed-in person sees here.
	fn signed_in(&self) -> Element {
		let this = *self;
		let signing_out = self.is_signing_out();

		View()
			.class("gap-3")
			.child(Status("You're signed in.").class(color::INK_2.text))
			.children(self.message(self.sign_out.error()))
			.child(
				Button(if signing_out {
					"Signing out…"
				} else {
					"Sign out"
				})
				.enabled(!signing_out)
				.aria_busy(signing_out)
				.on_press(move || this.sign_out())
				.class(secondary()),
			)
	}

	/// The session couldn't be read, such as when the server is down.
	fn unreachable(&self, error: &ErrorResponse) -> Element {
		let session = self.session;

		View()
			.class("gap-3")
			.child(Alert(sentence(&error.message)).class(classes(&["text-sm", color::BREAKS.text])))
			.child(
				Button("Try again")
					.on_press(move || drop(session.refetch()))
					.class(secondary()),
			)
	}

	/// What went wrong, if anything: a problem with what was typed first,
	/// then the server's answer.
	fn message(&self, error: Option<ErrorResponse>) -> Option<Element> {
		let text = match (self.problem.get(), error) {
			(Some(problem), _) => problem,
			// The button counts down; once it reaches zero, the refusal no
			// longer applies. Without a timer the screen cannot count down,
			// so it keeps the server's message and offers a manual retry.
			(None, Some(error))
				if retry_after(&error).is_some() && self.wait.get() == 0 && !self.manual.get() =>
			{
				return None;
			}

			(None, Some(error)) => sentence(&error.message),
			(None, None) => return None,
		};

		Some(Alert(text).class(classes(&["text-sm", color::BREAKS.text])))
	}

	fn sign_in_with_passkey(&self) {
		self.asked_for_passkey.set(true);
		self.passkey.mutate(PasskeyMode::Prompt);
	}

	/// Signs in with a provider. A browser leaves for its page and reads
	/// the outcome when it comes back; a native app gets it once the system
	/// browser closes.
	fn continue_with(&self, provider: &str) {
		cancel_passkey_sign_in();
		let this = *self;
		self.provider.mutate_with(
			StartProvider {
				provider: provider.to_owned(),
				redirect_to: None,
				prompt: None,
			},
			MutateCallbacks::new().on_success(move |_| show_outcome(this.outcome, this.second)),
		);
	}

	fn complete_with_passkey(&self) {
		let this = *self;
		self.passkey_second.mutate_with(
			(),
			MutateCallbacks::new()
				.on_success(move |_| this.second.set(None))
				.on_error(move |failed: ErrorArgs<ErrorResponse, (), ()>| {
					if failed.error.error == "sign_in_expired" {
						this.start_over();
					}
				}),
		);
	}

	fn send_code(&self) {
		cancel_passkey_sign_in();
		let email = self.email.get_untracked().trim().to_owned();

		if !looks_like_email(&email) {
			self.problem.set(Some(
				"Enter an email address, such as ada@example.com.".into(),
			));

			return;
		}

		self.problem.set(None);
		self.verify.reset();
		let sent_to = self.sent_to;
		let wait = self.wait;
		let manual = self.manual;
		let countdown = self.countdown;
		self.send.mutate_with(
			email.clone(),
			MutateCallbacks::new()
				.on_success(move |_| sent_to.set(Some(email)))
				.on_error(move |failed| hold_off(wait, manual, countdown, &failed.error)),
		);
	}

	fn verify_code(&self) {
		let Some(email) = self.sent_to.get_untracked() else {
			return;
		};
		let code = self.code.get_untracked().trim().to_owned();

		if code.is_empty() {
			self.problem
				.set(Some("Enter the code from the email.".into()));

			return;
		}

		self.problem.set(None);
		let this = *self;
		self.verify.mutate_with(
			EmailCode { email, code },
			MutateCallbacks::new()
				// Signed in, the session query holds the new session, so the
				// screen moves on by itself; otherwise it asks for the second
				// factor.
				.on_success(move |success| {
					this.code.set(String::new());
					this.sent_to.set(None);

					if let SignInStep::SecondFactor(prompt) = &success.data {
						this.second.set(Some(prompt.clone()));
					}
				})
				.on_error(move |failed| {
					hold_off(this.wait, this.manual, this.countdown, &failed.error);
				}),
		);
	}

	fn complete(&self) {
		let code = self.factor_code.get_untracked().trim().to_owned();

		if code.is_empty() {
			self.problem
				.set(Some("Enter the code from your authenticator app.".into()));

			return;
		}

		self.problem.set(None);
		let this = *self;
		self.finish.mutate_with(
			code,
			MutateCallbacks::new()
				.on_success(move |_| {
					this.factor_code.set(String::new());
					this.second.set(None);
				})
				.on_error(move |failed: ErrorArgs<ErrorResponse, String, ()>| {
					if failed.error.error == "sign_in_expired" {
						this.start_over();
						this.problem.set(Some(
							"That took too long. Enter your email address to start again.".into(),
						));
					} else {
						hold_off(this.wait, this.manual, this.countdown, &failed.error);
					}
				}),
		);
	}

	fn start_over(&self) {
		self.code.set(String::new());
		self.factor_code.set(String::new());
		self.sent_to.set(None);
		self.second.set(None);
		self.problem.set(None);
		self.outcome.set(None);
		// Starting over may use another address, so stop this address's
		// countdown. The server still refuses an attempt that is too early,
		// and the next refusal starts a fresh one.
		self.wait.set(0);
		self.manual.set(false);

		let _ = self
			.countdown
			.try_update(|countdown| *countdown = countdown.wrapping_add(1));
		self.send.reset();
		self.verify.reset();

		self.finish.reset();
		self.passkey_second.reset();
	}
}

impl Default for SignIn {
	fn default() -> Self {
		Self::new()
	}
}

/// After a `rate_limited` answer, counts `wait` down a second at a time from
/// the server's `retry_after`. The buttons stay disabled until it reaches
/// zero. A host without a usable timer cannot count down: the screen then
/// keeps the server's message and enables a manual retry, so an old host never
/// leaves the button disabled forever or claims time that did not pass.
fn hold_off(
	wait: RwSignal<u64>,
	manual: RwSignal<bool>,
	countdown: RwSignal<u64>,
	error: &ErrorResponse,
) {
	let Some(seconds) = retry_after(error) else {
		return;
	};
	// A mutation can answer after sign-out disposed this screen. Touching a
	// disposed signal must not panic; the generation check below then stops.
	let _ = wait.try_set(seconds);
	let _ = manual.try_set(false);

	let Some(generation) = countdown.try_update(|countdown| {
		*countdown = countdown.wrapping_add(1);
		*countdown
	}) else {
		return;
	};

	leptoskit::reactive::spawn_local(count_down(
		wait,
		manual,
		countdown,
		generation,
		|duration| leptoskit::query::try_sleep(duration),
	));
}

/// The countdown itself, apart from spawning it so its generation and timer
/// failure handling can be tested without an executor. Every sleep is
/// checked against `generation`: a newer refusal, starting over, or the
/// screen's owner going away stops this one before it changes anything.
async fn count_down(
	wait: RwSignal<u64>,
	manual: RwSignal<bool>,
	countdown: RwSignal<u64>,
	generation: u64,
	sleep: impl Fn(
		Duration,
	)
		-> leptoskit::query::BoxFuture<'static, Result<(), leptoskit::query::SleepError>>,
) {
	while wait.try_get_untracked().is_some_and(|left| left > 0) {
		if countdown.try_get_untracked() != Some(generation) {
			return;
		}

		if sleep(Duration::from_secs(1)).await.is_err() {
			// No timer, or the host rejected it: stop counting, keep the
			// server's retry-after message, and let the person try again
			// by hand. The server still refuses too early.
			if countdown.try_get_untracked() == Some(generation) {
				let _ = wait.try_set(0);
				let _ = manual.try_set(true);
			}

			return;
		}

		if countdown.try_get_untracked() != Some(generation) {
			return;
		}

		wait.try_update(|left| *left = left.saturating_sub(1));
	}
}

/// How many seconds to wait before trying again, when the server refused
/// because of too many attempts.
pub fn retry_after(error: &ErrorResponse) -> Option<u64> {
	if error.error == "rate_limited" {
		Some(error.retry_after.unwrap_or(1).max(1))
	} else {
		None
	}
}

/// What a passkey or provider failure says to the person.
pub fn passkey_problem(error: &ErrorResponse) -> String {
	match error.error.as_str() {
		"cancelled" => "No passkey was used.".to_owned(),
		"unsupported" => "This device can't use that yet. Use your email instead.".to_owned(),
		_ => sentence(&error.message),
	}
}

/// What a wallet sign-in that failed says to the person.
pub fn wallet_problem(error: &ErrorResponse) -> String {
	match error.error.as_str() {
		"cancelled" => "Nothing was signed.".to_owned(),
		"unknown_wallet" => {
			"That wallet can't sign in here. Sign in another way, then let it sign in from \
			 Security."
				.to_owned()
		}
		"wallet_failed" => "That wallet's signature didn't work. Try again.".to_owned(),
		"no_wallet" => "That wallet isn't available here anymore.".to_owned(),
		_ => passkey_problem(error),
	}
}

/// What a provider sign-in that came back failed says to the person.
pub fn provider_failure(code: &str) -> String {
	match code {
		"cancelled" => "Signing in was cancelled.",
		"sign_in_expired" => "That took too long. Try again.",
		"disabled" => "This account is disabled.",
		"locked" => "This account is locked for a while after too many attempts.",
		"unknown_provider" => "That sign-in isn't set up.",
		_ => "Signing in with that account didn't work. Try again.",
	}
	.to_owned()
}

/// Whether `email` is worth sending to the server, which checks it properly.
pub fn looks_like_email(email: &str) -> bool {
	email
		.split_once('@')
		.is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.'))
		&& !email.contains(char::is_whitespace)
}

/// Shows how the last provider sign-in ended, with its second step when it
/// asked for one.
fn show_outcome(
	outcome: RwSignal<Option<ProviderOutcome>>,
	second: RwSignal<Option<SecondFactorPrompt>>,
) {
	let ended = provider_outcome();

	if let Some(ProviderOutcome::SecondFactor(factors)) = &ended {
		second.set(Some(SecondFactorPrompt {
			factors: factors.clone(),
			expires_in: 300,
		}));
	}

	outcome.set(ended);
}

/// A message as a sentence: a capital letter first and a full stop last.
pub fn sentence(message: &str) -> String {
	let message = message.trim();
	let mut characters = message.chars();
	let Some(first) = characters.next() else {
		return String::new();
	};
	let mut sentence = first.to_uppercase().collect::<String>();
	sentence.push_str(characters.as_str());

	if !sentence.ends_with(['.', '!', '?']) {
		sentence.push('.');
	}

	sentence
}

#[cfg(test)]
mod tests {
	use leptoskit::reactive::Owner;

	use super::*;

	fn refusal(error: &str, retry_after: Option<u64>) -> ErrorResponse {
		ErrorResponse {
			error: error.into(),
			message: "too many attempts; try again in 30 seconds".into(),
			retry_after,
		}
	}

	#[test]
	fn only_a_rate_limit_asks_to_wait() {
		assert_eq!(retry_after(&refusal("rate_limited", Some(30))), Some(30));
		assert_eq!(retry_after(&refusal("rate_limited", None)), Some(1));
		assert_eq!(retry_after(&refusal("invalid_code", Some(30))), None);
	}

	#[test]
	fn addresses_are_checked_loosely() {
		assert!(looks_like_email("ada@example.com"));
		assert!(!looks_like_email("ada"));
		assert!(!looks_like_email("@example.com"));
		assert!(!looks_like_email("ada@localhost"));
		assert!(!looks_like_email("ada @example.com"));
	}

	#[test]
	fn failures_are_explained_in_words() {
		assert_eq!(
			passkey_problem(&refusal("cancelled", None)),
			"No passkey was used."
		);
		assert!(passkey_problem(&refusal("unsupported", None)).contains("Use your email"));
		assert_eq!(
			passkey_problem(&refusal("passkey_failed", None)),
			"Too many attempts; try again in 30 seconds."
		);
		assert_eq!(provider_failure("cancelled"), "Signing in was cancelled.");
		assert!(provider_failure("provider").contains("didn't work"));
	}

	#[test]
	fn wallet_failures_are_explained_in_words() {
		for (code, words) in [
			("cancelled", "Nothing was signed."),
			("unknown_wallet", "That wallet can't sign in here."),
			("wallet_failed", "That wallet's signature didn't work."),
			("no_wallet", "That wallet isn't available here anymore."),
			("unsupported", "This device can't use that yet."),
		] {
			assert!(
				wallet_problem(&refusal(code, None)).starts_with(words),
				"{code}"
			);
		}
	}

	fn finished() -> leptoskit::query::BoxFuture<'static, Result<(), leptoskit::query::SleepError>>
	{
		Box::pin(std::future::ready(Ok(())))
	}

	fn failed(
		error: leptoskit::query::SleepError,
	) -> leptoskit::query::BoxFuture<'static, Result<(), leptoskit::query::SleepError>> {
		Box::pin(std::future::ready(Err(error)))
	}

	/// Polls a future whose timer the test controls: every fake sleep here is
	/// ready, so a pending loop is a bug and the timeout below says so.
	fn ready<F: Future>(future: F) -> F::Output {
		let mut future = std::pin::pin!(future);
		let waker = std::task::Waker::noop();
		let mut context = std::task::Context::from_waker(waker);

		for _ in 0..100 {
			match future.as_mut().poll(&mut context) {
				std::task::Poll::Ready(output) => return output,
				std::task::Poll::Pending => std::thread::yield_now(),
			}
		}

		panic!("the countdown waited on a timer the test made ready");
	}

	#[test]
	fn a_host_timer_counts_the_whole_wait_down() {
		let owner = Owner::new();
		owner.with(|| {
			let wait = RwSignal::<u64>::new(3);
			let manual = RwSignal::<bool>::new(false);
			let countdown = RwSignal::<u64>::new(7);
			let slept = std::cell::Cell::new(0);

			ready(count_down(wait, manual, countdown, 7, |_| {
				slept.set(slept.get() + 1);
				finished()
			}));

			assert_eq!(slept.get(), 3, "one sleep for each second");
			assert_eq!(wait.get_untracked(), 0);
			assert!(
				!manual.get_untracked(),
				"a real countdown needs no manual retry"
			);
		});
	}

	#[test]
	fn a_missing_or_rejected_timer_never_claims_the_wait_elapsed() {
		let owner = Owner::new();
		owner.with(|| {
			for error in [
				leptoskit::query::SleepError::Unavailable,
				leptoskit::query::SleepError::Rejected,
			] {
				let wait = RwSignal::<u64>::new(30);
				let manual = RwSignal::<bool>::new(false);
				let countdown = RwSignal::<u64>::new(1);

				ready(count_down(wait, manual, countdown, 1, |_| failed(error)));

				assert_eq!(wait.get_untracked(), 0, "no time was measured");
				assert!(
					manual.get_untracked(),
					"the server's message stays and a manual retry is enabled"
				);
			}
		});
	}

	#[test]
	fn a_newer_refusal_or_start_over_stops_an_older_countdown() {
		let owner = Owner::new();
		owner.with(|| {
			let wait = RwSignal::<u64>::new(9);
			let manual = RwSignal::<bool>::new(false);
			let countdown = RwSignal::<u64>::new(1);

			// Starting over clears the wait and invalidates what came before.
			wait.set(0);
			let _ = countdown.try_update(|countdown| *countdown = countdown.wrapping_add(1));
			ready(count_down(wait, manual, countdown, 1, |_| finished()));
			assert_eq!(
				wait.get_untracked(),
				0,
				"the old countdown changed the new wait"
			);

			let wait = RwSignal::<u64>::new(9);
			let manual = RwSignal::<bool>::new(false);
			// A newer refusal bumps the generation before its own countdown.
			let countdown = RwSignal::<u64>::new(2);
			ready(count_down(wait, manual, countdown, 1, |_| finished()));
			assert_eq!(
				wait.get_untracked(),
				9,
				"the old countdown changed the new wait"
			);
			assert!(!manual.get_untracked());
		});
	}

	#[test]
	fn a_disposed_screen_stops_its_countdown_without_panicking() {
		let owner = Owner::new();
		let wait = owner.with(|| RwSignal::<u64>::new(3));
		let manual = owner.with(|| RwSignal::<bool>::new(false));
		let countdown = owner.with(|| RwSignal::<u64>::new(1));

		// The first timer resolves after the owner is gone; the countdown must
		// touch no disposed signal and must not claim a wait it couldn't
		// finish.
		ready(count_down(wait, manual, countdown, 1, move |_| {
			owner.cleanup();
			finished()
		}));

		assert!(wait.try_get_untracked().is_none());
		assert!(manual.try_get_untracked().is_none());
	}

	#[test]
	fn a_disposed_screen_ignores_a_late_refusal() {
		let owner = Owner::new();
		let wait = owner.with(|| RwSignal::<u64>::new(0));
		let manual = owner.with(|| RwSignal::<bool>::new(false));
		let countdown = owner.with(|| RwSignal::<u64>::new(1));
		owner.cleanup();

		// A mutation's error can arrive after sign-out. Touching the disposed
		// signals must not panic, and no timer task is started.
		hold_off(wait, manual, countdown, &refusal("rate_limited", Some(30)));
	}

	#[test]
	fn messages_read_as_sentences() {
		assert_eq!(
			sentence("that code didn't work; ask for a new one"),
			"That code didn't work; ask for a new one."
		);
		assert_eq!(sentence("Done!"), "Done!");
		assert_eq!(sentence("  "), "");
	}
}
