# Smooth Messages Server 0.2.1

**Requires macOS 14.0 or later.** The disk image includes Apple silicon and Intel builds of the app, service and Messages connector. Install Tailscale separately on both computers.

| Release file | SHA-256 |
| --- | --- |
| `Smooth-Messages-Server-0.2.1-universal.dmg` | `2bd92f315dcc9bb1c96b33a6d50880ac588a6acf52a7bae00de3e88525aa7803` |

## Setup and pairing

1. Open the disk image, drag **Smooth Messages Server** to **Applications**, eject the disk and open the installed app. Choose **Get started**.
2. Sign in to Tailscale on both computers with the same account. When the Mac shows **This Mac is connected** and the PC is connected, choose **Continue**.
3. In **Set up Messages**, choose **Open Messages** to confirm sign-in, then **Check connection**. This checks one conversation listing. Review the permission prompts. A Tailscale HTTPS certificate can put the Mac’s network name in public certificate records.
4. At **Ready to pair**, choose **Create pairing code** and **Copy pairing code**. Transfer the code privately and paste it into **Connect to Mac → Pair this PC** on Windows within five minutes. Only pair a trusted PC. It can read recent messages, open attachments and send messages as the user.
5. Leave the app open and the Mac awake. **Pause** stops access temporarily. **Manage PC → Forget PC** revokes future access.

## Compatibility with 0.2.0

No pairing or media protocol changes. The invitation format, five-minute validity, private HTTPS port 8443, authentication, pairing, RPC and media endpoints are unchanged. Existing pairings remain valid. Version 0.2.1 fixes Tailscale detection on launches from Finder. An unreadable status now offers **Check again**.

## Verification

- Formatting and Clippy passed. All 13 Rust tests passed, including command-line selection, network state handling, private routing, pairing over local HTTP, replay rejection, restart, replacement, revocation and media validation.
- Preview and release builds passed. Apple accepted the Developer ID signed app and disk image separately. Both stapled tickets, Gatekeeper assessments, strict signatures, image integrity and the checksum passed.
- Verified arm64 and x86_64 slices and minimum macOS versions. On Apple silicon, verified the installed app after ejecting the test image. A normal launch reached **This Mac is connected** with no special launch settings.
- Windows resource staging tests on macOS reproduced the exact image and rejected a preview, an older version, altered bytes and an existing destination.

Native Windows installation, live pairing, sending, attachment transfer and clean-machine tests on both Mac architectures remain to be verified. Use designated test devices and synthetic conversations.
