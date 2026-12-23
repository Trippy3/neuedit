# Security

Please report vulnerabilities in private: open the repository's **Security** tab on GitHub
and choose **Report a vulnerability**. Do not open a public issue. English and Japanese are
both fine. Neu Edit is maintained by one person, so no response time is promised.

Only the latest version is supported.

## What counts

Neu Edit opens files that other programs wrote, so a file must not be able to do more than
be shown. Please report, for example, a file that

- reaches the network from the HTML view,
- reads files outside its own folder, or dotfiles such as `.env`, from the HTML view,
- opens a link in your browser that you did not click,
- runs a program, or writes a file you did not save.

An HTML page running its own scripts inside the view is intended.
