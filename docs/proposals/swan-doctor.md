# Swan Doctor proposal

## Summary

This proposal introduces `swan doctor`, a diagnostic command that checks a Swan installation and the current project, then reports actionable findings.

The initial goal is a reliable, offline-first diagnostic tool. It should explain problems and suggest fixes before attempting to modify anything.

## Proposed user experience

```text
swan doctor
swan doctor --verbose
swan doctor --json
```

Example output (illustrative):

```text
Swan Doctor

Environment
  ✓ swanup is available
  ✓ swan is available
  ✓ swanc is available
  ✓ compiler version is supported

Project
  ✓ swan.toml found
  ✓ entry file exists
  ⚠ unused variable: user_count

Summary: 1 warning, 0 errors
```

The command should also work outside a project directory, performing installation and environment checks while clearly reporting that project checks were skipped.

## Initial diagnostic areas

1. **Installation and environment**
   - Locate `swan`, `swanc`, and `swanup` where applicable.
   - Report versions and detect obvious version mismatches.
   - Check platform support and relevant environment configuration.
2. **Project structure**
   - Find the project root and parse `swan.toml`.
   - Check that configured source and entry paths exist.
   - Identify malformed or missing project metadata.
3. **Compiler health**
   - Run the existing check pipeline against the configured entry point.
   - Preserve compiler diagnostics rather than reimplementing parsing or type checking.
4. **Dependencies**
   - Check declared local/path dependencies and lockfile consistency.
   - Report unavailable dependencies without silently changing project files.
5. **Actionable output**
   - Group findings by category and severity.
   - Include concise explanations and suggested next steps.
   - Provide stable machine-readable JSON output for editor integrations and CI.

## Safety and UX requirements

- `swan doctor` is read-only by default.
- Never delete, overwrite, install, or update files during a normal diagnostic run.
- Any future repair mode must show the planned changes and require explicit user confirmation.
- A failed optional check should not hide results from other checks.
- Exit codes should distinguish a healthy run, findings that need attention, and an execution failure; exact values should be documented before implementation.
- Output should respect existing color and non-interactive terminal behavior.

## Implementation direction

- Add the command to the existing `swan` CLI rather than creating a second executable initially.
- Reuse existing project discovery, manifest loading, compiler checking, and diagnostic infrastructure.
- Keep individual checks small and independently testable.
- Avoid introducing dependencies unless a concrete requirement justifies them.
- Keep the first release cross-platform and offline-first.

## Suggested rollout

### Phase 1: MVP
- Installation/version checks.
- Project root and manifest checks.
- Entry-file existence checks.
- Compiler check for the project entry point.
- Human-readable summary and documented exit codes.

### Phase 2: Deeper diagnostics
- Dependency and lockfile checks.
- Source-tree checks.
- JSON output with a documented schema.
- Tests for missing tools, malformed manifests, missing entry files, and mixed warning/error results.

### Phase 3: Integrations
- VS Code and Zed integration.
- CI-friendly output.
- Optional, explicitly confirmed repair suggestions.

## Acceptance criteria

- `swan doctor` works both inside and outside a Swan project.
- Missing tools and invalid project configuration produce actionable messages.
- Existing compiler diagnostics are surfaced accurately.
- The default command does not mutate project or installation files.
- Tests cover healthy, warning, error, and partial-check scenarios.
- Help output and documentation describe the command and its exit behavior.

This PR proposes the design and rollout only. It does not claim that the command has been implemented.
