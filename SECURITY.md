# Security policy

SCOUR can move files to the trash and delete them permanently, so bugs that make
it touch the wrong file are treated as security issues.

## In scope

- Cleanup acting on a path other than the one shown in the confirmation dialog
- Following a symlink or crossing a mount point when it should not
- Removing every copy of a duplicate group
- Privilege escalation or writing outside the chosen trash directory
- Crashes or hangs triggered by crafted file names or directory trees

## Reporting

Please **do not open a public issue**. Use GitHub's private
[vulnerability reporting](https://github.com/ertodebana/scour/security/advisories/new)
instead and include:

- the SCOUR version (`scour --version`) and distribution
- the steps or a script that recreates the directory tree
- what happened and what you expected

You should get a reply within a week. Fixes are released as soon as they are
ready and credited in the release notes unless you ask otherwise.

## Supported versions

Only the latest release on `main` receives fixes.
