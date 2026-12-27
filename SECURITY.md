# Security policy

This page says how to report a security problem in the Neurotrader SDK for Rust. A security problem
is a defect that someone could use to harm the people who use the SDK or Neurotrader. An example is
a way to make the boundary between a plugin and the application read or write memory that it should
not.

## Reports

Do not open an issue for a security problem. An issue is public, so everyone could read the problem
before a fix exists. Report it in private instead, in one of two ways:

- Select **Report a vulnerability** on the **Security** tab of this repository. GitHub then opens a
  report that only you and the maintainers can read.
- Write to security@sigmastone.io.

Say what you found, which commit of the SDK it affects and how to reproduce it. A proof of concept
helps. Reports in English or German are welcome.

We acknowledge a report within three working days and tell you what we will do about it. We keep you
informed while we work on a fix, and we tell you when the fix is released. The policy at
<https://neurotrader.sigmastone.io/security> has the details. It also says what we ask of someone
who tests our software, and what is out of scope.

## Supported versions

The SDK has no numbered release yet. A fix is made on the branch `dev`, which is the only supported
line of the SDK.
