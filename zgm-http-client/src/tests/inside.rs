//! The addresses inside a network: which they are, and that the client sends nothing to them.

use std::net::{IpAddr, SocketAddr};

use super::post_form::FORM;
use super::server::Listener;
use crate::inside::{is_inside, outside_only};
use crate::{HttpClient, HttpClientError};

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn the_addresses_inside_a_network_are_inside() {
    let inside = [
        // This network, a private one, those of operators, this server.
        "0.0.0.0",
        "0.255.255.255",
        "10.0.0.0",
        "10.255.255.255",
        "100.64.0.0",
        "100.127.255.255",
        "127.0.0.1",
        "127.255.255.255",
        // A link, with the keys of a server in a cloud.
        "169.254.0.0",
        "169.254.169.254",
        "169.254.255.255",
        "172.16.0.0",
        "172.31.255.255",
        // Protocols, documentation, the relays of 6to4, private, measuring.
        "192.0.0.0",
        "192.0.0.255",
        "192.0.2.1",
        "192.88.99.1",
        "192.168.0.0",
        "192.168.255.255",
        "198.18.0.0",
        "198.19.255.255",
        "198.51.100.1",
        "203.0.113.1",
        // Multicast, reserved, broadcast.
        "224.0.0.1",
        "239.255.255.255",
        "240.0.0.1",
        "255.255.255.255",
        // IPv6: nothing, this server, an old carrier of IPv4.
        "::",
        "::1",
        "::8.8.8.8",
        // IPv4 carried in IPv6, judged by itself.
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.5",
        "::ffff:169.254.169.254",
        "64:ff9b::7f00:1",
        "64:ff9b::a00:5",
        "2002:7f00:1::",
        "2002:a9fe:a9fe::",
        // NAT64 of a network of its own, private (AWS's keys at fd00:ec2::254), a link,
        // the old sites, multicast, discarded.
        "64:ff9b:1::1",
        "fc00::1",
        "fd00:ec2::254",
        "fe80::1",
        "fec0::1",
        "ff02::1",
        "100::1",
        // Inside the global block: protocols (Teredo), documentation.
        "2001::1",
        "2001:1ff:ffff::1",
        "2001:db8::1",
        "3fff::1",
    ];
    for address in inside {
        assert!(is_inside(ip(address)), "{address}");
    }
}

#[test]
fn the_addresses_of_the_internet_are_not_inside_also_next_to_the_edges() {
    let outside = [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "142.250.74.46",
        // Just outside the edges of the blocks of IPv4.
        "9.255.255.255",
        "11.0.0.0",
        "100.63.255.255",
        "100.128.0.0",
        "126.255.255.255",
        "128.0.0.0",
        "169.253.255.255",
        "169.255.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "192.0.1.0",
        "192.0.3.0",
        "192.167.255.255",
        "192.169.0.0",
        "198.17.255.255",
        "198.20.0.0",
        "223.255.255.255",
        // IPv6 of the internet: Google, Cloudflare, just after the protocols.
        "2001:4860:4860::8888",
        "2606:4700:4700::1111",
        "2a00:1450:4001:82a::200e",
        "2001:200::1",
        // IPv4 of the internet carried in IPv6.
        "::ffff:8.8.8.8",
        "64:ff9b::808:808",
        "2002:808:808::",
    ];
    for address in outside {
        assert!(!is_inside(ip(address)), "{address}");
    }
}

#[test]
fn a_name_that_points_also_inside_is_refused_whole() {
    let outside: SocketAddr = "93.184.216.34:443".parse().unwrap();
    let also_outside: SocketAddr = "[2606:4700:4700::1111]:443".parse().unwrap();
    let inside: SocketAddr = "10.0.0.5:443".parse().unwrap();

    assert!(outside_only(vec![outside, inside]).is_err());
    assert!(outside_only(vec![inside]).is_err());
    assert_eq!(
        outside_only(vec![outside, also_outside]).unwrap(),
        [outside, also_outside]
    );
}

#[tokio::test]
async fn an_address_written_inside_is_refused_in_every_spelling_and_nothing_is_sent() {
    let listener = Listener::start().await;
    let port = listener
        .address("https", "")
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    let client = HttpClient::builder().build().unwrap();

    let addresses = [
        format!("https://127.0.0.1:{port}/token"),
        format!("https://[::1]:{port}/token"),
        // 127.0.0.1 as one number, and with a part in hexadecimal.
        format!("https://2130706433:{port}/token"),
        format!("https://0x7f.1:{port}/token"),
        format!("https://[::ffff:127.0.0.1]:{port}/token"),
        "https://169.254.169.254/latest/meta-data/".to_owned(),
        "https://10.0.0.5/".to_owned(),
    ];
    for address in addresses {
        let error = client
            .post_form(&address)
            .form(FORM)
            .call()
            .await
            .unwrap_err();
        assert!(
            matches!(error, HttpClientError::InsideAddress),
            "{address}: {error:?}"
        );
    }
    assert_eq!(listener.connections(), 0);
}

#[tokio::test]
async fn a_name_that_points_inside_is_refused_and_nothing_is_sent() {
    let listener = Listener::start().await;
    let port = listener
        .address("https", "")
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    let client = HttpClient::builder().build().unwrap();

    // The resolver of the system gives 127.0.0.1, and maybe ::1, for it.
    let error = client
        .post_form(&format!("https://localhost:{port}/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::InsideAddress), "{error:?}");
    assert_eq!(
        error.to_string(),
        "the address of the request, or one its name points to, is inside a network"
    );
    assert_eq!(listener.connections(), 0);
}
