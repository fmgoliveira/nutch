# Security policy

## Supported versions

Only the latest release gets fixes.

## Reporting a vulnerability

Please report security problems privately, not in a public issue. Use GitHub's [private vulnerability reporting](https://github.com/fmgoliveira/nutch/security/advisories/new) ("Report a vulnerability" on the Security tab).

Include what you found, how to reproduce it and what an attacker could do with it. You will get an answer within a week. Once a fix is released you will be credited in the advisory unless you would rather not be.

## What is in scope

Nutch runs with your user's rights and handles a few things worth a careful look:

- the local hook endpoint (`hooks.enabled`, loopback only) that accepts JSON from other programs;
- script widgets, which run commands named in your config;
- the tray hook DLL loaded into Explorer (`nutch_trayhook.dll`);
- reading Claude Code's OAuth token from `~/.claude/.credentials.json` to show usage;
- Wi-Fi passwords typed into the Controls view;
- `install.ps1`, which trusts the release's certificate in the machine's Trusted People store.

Anything that lets another user, another machine or a web page reach these is in scope.
