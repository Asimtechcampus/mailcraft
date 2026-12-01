// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the client calls itself in EHLO (#1885): the domain of the account's address, never
//! anything about this machine; `[127.0.0.1]` when that address gives no host name to use.

use super::*;
use crate::send::client_name;

/// The account of the other tests, under `email`.
fn at(email: &str) -> Account {
    Account { email: email.into(), ..account(None, None) }
}

#[test]
fn the_client_greets_the_server_with_the_account_domain() {
    let smtp = Fake::smtp(smtp_world());
    assert_eq!(send(&account(None, Some(&smtp)), PASSWORD, &hello()), Ok(()));
    {
        let world = smtp.world();
        assert_eq!(world.log.first().map(String::as_str), Some("EHLO example.org"));
        assert_eq!(world.delivered.len(), 1);
    }
    // Testing the account greets the same way.
    smtp.world().log.clear();
    assert_eq!(test_account(&account(None, Some(&smtp)), PASSWORD), Ok(()));
    assert_eq!(smtp.world().log.first().map(String::as_str), Some("EHLO example.org"));
}

#[test]
fn the_domain_is_given_in_lower_case_without_its_final_dot() {
    assert_eq!(client_name(&at("Ada@Mail.Example.ORG.")), "mail.example.org");
    assert_eq!(client_name(&at("  ada@example.org  ")), "example.org");
    assert_eq!(client_name(&at("ada@xn--bcher-kva.example")), "xn--bcher-kva.example");
}

#[test]
fn an_address_without_a_usable_host_name_greets_with_the_address_literal() {
    let long_label = format!("ada@{}.example", "a".repeat(64));
    let long_name = format!("ada@{}example", "abcdefghi.".repeat(26));
    for email in [
        "",
        "ada",
        "ada@",
        "ada@localhost",
        "ada@mail.localhost",
        "ada@example",
        "ada@192.0.2.1",
        "ada@[192.0.2.1]",
        "ada@[IPv6:2001:db8::1]",
        "ada@bücher.example",
        "ada@-example.org",
        "ada@example-.org",
        "ada@example..org",
        "ada@.example.org",
        "ada@exa_mple.org",
        "ada@example.org\r\nRCPT TO:<eve@example.net>",
        "ada@example.org evil",
        long_label.as_str(),
        long_name.as_str(),
    ] {
        assert_eq!(client_name(&at(email)), "[127.0.0.1]", "{email:?}");
    }
}

#[test]
fn a_message_from_another_sender_address_greets_with_the_account_own_domain() {
    // EHLO comes before any message: one connection may carry mail from several addresses.
    let smtp = Fake::smtp(smtp_world());
    let alias = mailcraft_model::SenderAddress { email: "support@product.example".into(), display_name: String::new(), signature: String::new() };
    let account = Account { sender_addresses: vec![alias], ..account(None, Some(&smtp)) };
    let message = Message { from: Address::new("Support", "support@product.example"), ..hello() };
    assert_eq!(send(&account, PASSWORD, &message), Ok(()));
    let world = smtp.world();
    assert_eq!(world.log.first().map(String::as_str), Some("EHLO example.org"));
    assert_eq!(world.delivered[0].from, "support@product.example");
}
