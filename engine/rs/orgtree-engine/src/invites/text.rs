//! Every sentence about invite files (docs/rust-engine/orgtree-invites.md, "Every text").

pub const DAMAGED: &str = "This isn't a readable Orgtree invite.";
pub const NEWER: &str = "This invite was made by a newer Orgtree. Update Orgtree to open it.";
pub const SAYS_LESS: &str = "This file is named like an invite to single organizations, but it gives full access to an Orgtree. It was renamed or changed, so it isn't opened. Ask whoever sent it for a new one.";
pub const USED: &str = "This invite was already used. Each invite works for one computer. Ask for a new one.";
pub const EXPIRED: &str = "This invite ran out. Ask for a new one.";
pub const REVOKED: &str = "This invite was taken back by its owner.";
pub const UNKNOWN: &str = "The computer at that address doesn't know this invite. Ask for a new one.";
pub const UNSHARED: &str = "Its owner no longer shares these organizations.";
pub const OWN: &str = "This invite is for this computer's own Orgtree. Open it on the other computer.";
pub const TOO_MANY: &str = "20 invites are already open. Take one back first, or wait for one to run out.";
pub const NO_INVITE: &str = "That invite is not open any more.";
pub const NO_ORG: &str = "Choose at least one organization.";
pub const NOT_SHARED_YET: &str = "Turn remote access on for each organization you choose first.";
pub const NO_ADDRESS: &str = "Other computers can't reach this one yet, so an invite would lead nowhere. Give the address of your tunnel or proxy, or choose another place for remote access to listen (App settings, Remote access).";
pub const SAY_ADDRESS: &str = "Say at which address other computers reach this engine, like https://orgtree.example.com or http://100.x.y.z:7430.";
pub const BAD_ADDRESS: &str = "An address is a host other computers can reach: https, or http on a private network or Tailscale.";
pub const SAY_ACCESS: &str = "Say what the invite gives: \"org\" with the organizations, or \"full\".";
pub const BAD_VALIDITY: &str = "An invite is valid for 1h, 1d or 7d.";

#[nolog]
pub fn ran_out(at: &str) -> String {
    format!("This invite ran out on {at}. Ask for a new one.")
}

/// No address of the file answered. What may help depends on how it is reached.
#[nolog]
pub fn unreachable(name: &str, tailscale: bool, private: bool) -> String {
    let hint = match (tailscale, private) {
        (true, _) => " Is Tailscale running on both computers?",
        (false, true) => " Are both computers on the same network?",
        _ => "",
    };
    format!("Couldn't reach {name}. Is it on, with Orgtree running?{hint} The invite was not used.")
}

/// The file claims to come from a computer this one is connected to, and what answers can't show that it is.
#[nolog]
pub fn unproven(name: &str) -> String {
    format!("This invite says it comes from {name}, which you're connected to, but the computer that answered couldn't prove it. Nothing was changed and the invite was not used. If {name} was set up again, remove its connection here and open the invite again. If you didn't expect this file, delete it.")
}

#[nolog]
pub fn someone_else(name: &str) -> String {
    format!("A different computer answers at that address, not {name}. The invite was not used.")
}
