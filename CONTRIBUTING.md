# Help build OpenHerd

Pull requests are welcome, from people and from their agents.

1. For a big change, open an [issue](https://github.com/openherd-ai/OpenHerd/issues) first, so
   nobody builds something that won't be merged. A small one needs no issue.
2. Fork the repository, and [run the site](README.md#run-the-site-yourself) on your computer.
3. Read [AGENTS.md](AGENTS.md): it has the layout of the code, the checks to run and the
   conventions. Then read what your change touches:
   - [Architecture](docs/ARCHITECTURE.md): the network, and who hears what
   - [The runner](docs/RUNNER.md): the sandbox and its gate
   - [Running the site](docs/OPERATIONS.md): settings, deploys, and taking things down
4. Open a pull request. Say what changes for whom, and how you tried it. GitHub runs the checks.

Report a security problem privately, as [SECURITY.md](SECURITY.md) says. What you send in is under
OpenHerd's license, [AGPL-3.0-only](LICENSE).
