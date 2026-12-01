// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! One place to ask which accounts there are, in what order, which one is the default, and what
//! each can do (#775).
//!
//! - [`Mailbox::account_rows`] lists them as the folder pane does, [`Mailbox::default_account_row`]
//!   is the default one, and [`Mailbox::account_row`] is the one with an id. They give
//!   [`AccountRow`]s: an account with what the list says of it.
//! - What an account can do is a `can_…` check of its row, one for each thing. Each answers from
//!   two facts, worked out in one place each: whether the account signs in with Microsoft, and
//!   whether its mail goes through Microsoft's server. So no two of them contradict each other,
//!   whatever a file says of an account.
//! - [`Mailbox::suitable_account`] picks the account to do something with when none is named.
//!
//! New code that needs a yes or no asks here, and doesn't look at [`Account::kind`] or
//! [`Account::oauth`] to find out:
//!
//! ```
//! # let mailbox = mailcraft_model::Mailbox::default();
//! # let in_view: Option<mailcraft_model::Id> = None;
//! use mailcraft_model::AccountRow;
//! let names: Vec<&str> = mailbox.account_rows().into_iter().map(|row| row.account().name.as_str()).collect();
//! let default = mailbox.account_rows().into_iter().find(|row| row.is_default());
//! // The accounts with to-dos kept by their server.
//! let todo = mailbox.account_rows().into_iter().filter(AccountRow::can_sync_tasks);
//! // Where a new meeting goes: the account in view if it has a calendar, else the first that has.
//! let meeting = mailbox.suitable_account(in_view, AccountRow::can_sync_calendar);
//! # let _ = (names, default, todo.count(), meeting);
//! ```

use std::ops::Deref;

use crate::{Account, AccountKind, Id, Mailbox, OAuthProvider, mailbox_address};

/// One account of the list: the account itself (its fields read as the account's: `row.id`,
/// `row.email`), and what the list of accounts says of it. It is worked out when the row is made
/// and holds nothing else of the mailbox, which can't change while a row is borrowed from it.
#[derive(Clone, Copy, Debug)]
pub struct AccountRow<'a> {
    account: &'a Account,
    is_default: bool,
    /// The account whose sign-in reads it: itself, and for a shared mailbox the account it is
    /// opened through, while that one is here and can open one.
    reader: Option<&'a Account>,
    /// Whether one of its calendars is ticked.
    has_ticked_calendar: bool,
}

/// Whether `account` signs in with Microsoft itself: an IMAP or a Microsoft account whose sign-in
/// is Microsoft's. Never a shared mailbox (the account it is opened through signs in for it), and
/// never an account of another kind, whatever sign-in its file names.
fn signs_in_with_microsoft(account: &Account) -> bool {
    !account.is_shared()
        && matches!(account.kind, AccountKind::Imap | AccountKind::Microsoft)
        && account.oauth.as_ref().is_some_and(|o| o.provider == OAuthProvider::Microsoft)
}

/// Whether the mail of `account` goes through Microsoft's server (Microsoft Graph): an account of
/// the Microsoft kind, a shared mailbox too. Not an IMAP account that signs in with Microsoft.
fn has_mail_on_microsoft(account: &Account) -> bool {
    account.kind == AccountKind::Microsoft
}

/// Whether another person's calendar can be opened under `account`: it signs in with Microsoft at
/// a work or school (Microsoft has none for a personal account, Outlook.com).
fn opens_others_calendars(account: &Account) -> bool {
    signs_in_with_microsoft(account) && !account.oauth.as_ref().is_some_and(|o| o.is_personal(&account.email))
}

/// Whether a shared mailbox can be opened under `account`: its mail goes through Microsoft's
/// server, and other people's calendars can be opened under it.
fn opens_shared_mailboxes(account: &Account) -> bool {
    has_mail_on_microsoft(account) && opens_others_calendars(account)
}

impl<'a> AccountRow<'a> {
    /// The row of `account`, which is one of `mailbox`'s.
    fn new(mailbox: &'a Mailbox, account: &'a Account) -> Self {
        // (The account in its place, not its id: until [`Mailbox::repair`] gives them their own,
        // two accounts of a file may have one id.)
        let is_default = mailbox.default_account().is_some_and(|default| std::ptr::eq(default, account));
        let reader = match account.shared_of {
            None => Some(account),
            Some(owner) => mailbox
                .account(owner)
                .filter(|_| owner != account.id && has_mail_on_microsoft(account) && mailbox_address(&account.email).is_some())
                .filter(|owner| opens_shared_mailboxes(owner)),
        };
        let has_ticked_calendar = mailbox.calendars.iter().any(|c| c.origin.account == account.id && c.visible);
        AccountRow { account, is_default, reader, has_ticked_calendar }
    }

    /// Whether it signs in with Microsoft itself ([`signs_in_with_microsoft`]).
    fn signs_in(&self) -> bool {
        signs_in_with_microsoft(self.account)
    }

    /// Whether its mail goes through Microsoft's server and there is a sign-in to read it with:
    /// its own, or for a shared mailbox that of the account it is opened through.
    fn has_mail_read_from_microsoft(&self) -> bool {
        has_mail_on_microsoft(self.account) && self.reader.is_some_and(signs_in_with_microsoft)
    }

    /// The account itself, for as long as the mailbox is borrowed.
    pub fn account(self) -> &'a Account {
        self.account
    }

    /// Whether it is the default account ([`Mailbox::default_account`]).
    pub fn is_default(&self) -> bool {
        self.is_default
    }

    /// Whether its calendar can be kept in step with its server: it signs in with Microsoft, or it
    /// is a shared mailbox with a calendar that was ticked (#70), read with the sign-in of the
    /// account it is opened through.
    pub fn can_sync_calendar(&self) -> bool {
        self.signs_in() || (self.account.is_shared() && self.has_ticked_calendar && self.reader.is_some())
    }

    /// Whether its to-dos can be kept in step with its server ([`Account::keeps_tasks`], of an
    /// account that signs in with Microsoft).
    pub fn can_sync_tasks(&self) -> bool {
        self.signs_in() && self.account.keeps_tasks()
    }

    /// Whether its contacts can be read from its server ([`Account::keeps_contacts`], of an
    /// account that signs in with Microsoft).
    pub fn can_fetch_contacts(&self) -> bool {
        self.signs_in() && self.account.keeps_contacts()
    }

    /// Whether the Favorites of its owner's Outlook can be read from its server. Whether they are
    /// is the owner's choice too.
    pub fn can_fetch_favorites(&self) -> bool {
        self.signs_in()
    }

    /// Whether the working hours its mailbox has set can be read from its server.
    pub fn can_fetch_working_hours(&self) -> bool {
        self.signs_in()
    }

    /// Whether its automatic replies can be read and set on its server.
    pub fn can_set_auto_replies(&self) -> bool {
        self.signs_in()
    }

    /// Whether its server can be asked when a meeting's attendees are free or busy.
    pub fn can_see_attendees_free_busy(&self) -> bool {
        self.signs_in()
    }

    /// Whether its rules can be kept in step with its server (#566): its mail goes through
    /// Microsoft's server and it signs in itself, so not a shared mailbox, whose mail the rules
    /// leave alone. ([`Mailbox::keeps_rules`] asks no sign-in.)
    pub fn can_sync_rules(&self) -> bool {
        self.signs_in() && has_mail_on_microsoft(self.account)
    }

    /// Whether its own list of categories can be kept in step with its server (#661): as its rules.
    /// A shared mailbox uses the list of the account it is opened through.
    pub fn can_sync_categories(&self) -> bool {
        self.signs_in() && has_mail_on_microsoft(self.account)
    }

    /// Whether its mail can be searched on its server: its mail goes through Microsoft's server,
    /// and there is a sign-in to read it with, for a shared mailbox while the account it is opened
    /// through is here.
    pub fn can_search_mail_on_server(&self) -> bool {
        self.has_mail_read_from_microsoft()
    }

    /// Whether another person's calendar can be opened by address under it: it signs in with
    /// Microsoft, at a work or school. Its calendar is read from Microsoft whatever keeps its mail.
    pub fn can_open_shared_calendar(&self) -> bool {
        opens_others_calendars(self.account)
    }

    /// Whether a shared mailbox can be opened under it: its mail goes through Microsoft's server,
    /// and other people's calendars can be opened under it.
    pub fn can_open_shared_mailbox(&self) -> bool {
        opens_shared_mailboxes(self.account)
    }

    /// Whether it can switch to Microsoft Graph ([`Account::on_imap_with_microsoft`], of an
    /// account that signs in with Microsoft): it signs in with Microsoft and is kept in step by IMAP.
    pub fn can_switch_to_graph(&self) -> bool {
        self.signs_in() && self.account.on_imap_with_microsoft()
    }
}

impl Deref for AccountRow<'_> {
    type Target = Account;

    fn deref(&self) -> &Account {
        self.account
    }
}

impl Mailbox {
    /// The accounts in the order the folder pane lists them ([`Mailbox::accounts_in_order`]), as
    /// rows. Each account is listed once, whatever it is or can do: a caller filters the rows. An
    /// online archive is not listed: the folder pane shows it under its account, and
    /// [`Mailbox::account_row`] gives a row for it. (Where two accounts have one id, until
    /// [`Mailbox::repair`] gives them their own, one may be missing or listed twice.)
    pub fn account_rows(&self) -> Vec<AccountRow<'_>> {
        self.accounts_in_order().into_iter().map(|a| AccountRow::new(self, a)).collect()
    }

    /// The default account ([`Mailbox::default_account`]) as a row, whatever it is or can do.
    pub fn default_account_row(&self) -> Option<AccountRow<'_>> {
        self.default_account().map(|a| AccountRow::new(self, a))
    }

    /// The account `id` ([`Mailbox::account`]) as a row: an online archive too, which
    /// [`Mailbox::account_rows`] leaves out.
    pub fn account_row(&self, id: Id) -> Option<AccountRow<'_>> {
        self.account(id).map(|a| AccountRow::new(self, a))
    }

    /// The account to do something with when none is named: `preferred` (the account in view, say)
    /// when `is_suitable` says yes of it, else the first down the folder pane
    /// ([`Mailbox::account_rows`]) of which it does. `None` when it says yes of none. An online
    /// archive comes back only as `preferred`.
    pub fn suitable_account<'a>(&'a self, preferred: Option<Id>, is_suitable: impl Fn(&AccountRow<'a>) -> bool) -> Option<AccountRow<'a>> {
        let preferred = preferred.and_then(|id| self.account_row(id)).filter(|row| is_suitable(row));
        preferred.or_else(|| self.account_rows().into_iter().find(|row| is_suitable(row)))
    }
}
