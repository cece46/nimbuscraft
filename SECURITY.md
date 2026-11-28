# Security policy

## Report a vulnerability

Do not open a public issue for a security problem.

Report it privately on GitHub: **Security > Report a vulnerability** in
https://github.com/cece46/nimbuscraft/security/advisories/new

Give the version of NimbusCraft, your operating system, the steps to
reproduce the problem, and its effect. You get an answer within 7 days.

## Supported versions

Only the latest release gets security fixes. NimbusCraft installs updates
itself on Linux and Windows.

## Scope

NimbusCraft has access to your cloud accounts through rclone, and keeps
their tokens in its own `rclone.conf` (mode 600). Problems with a direct
effect on these tokens, on your files (sync, mount, deletion), or on the
update process (download, SHA-256 check) are in scope.

Problems of rclone itself go to the rclone project:
https://github.com/rclone/rclone/security
