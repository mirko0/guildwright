# Security

Guildwright holds a bot token that reaches every server it is in, so security problems matter here.

**Please report them privately:** on GitHub, open the **Security** tab and choose **Report a vulnerability**. Do not open a public issue. Include the steps to reproduce it, using a server of your own.

Only the latest version on `main` gets fixes.

## What counts

- Reading or changing a server that the person has no access to
- Doing something through Guildwright that the person could not do in Discord themselves
- Members gaining powerful permissions through a button, form or ticket
- Running a risky change without the approval page
- Secrets or other people's data in answers, logs or error messages

How the checks work is described in [docs/DESIGN.md](docs/DESIGN.md#security).

## If you run it yourself

Reset the bot token in the Discord Developer Portal at once if it may have leaked. The old one stops working immediately.
