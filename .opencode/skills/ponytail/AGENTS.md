# Ponytail Skill for OpenCode

This project uses the Ponytail skill to embody the "lazy senior developer" philosophy:
- Smallest change that fully solves the task
- Maximum reuse of existing code/patterns
- Minimum new code, maximum deletion
- One small test for non-trivial new logic
- Shortcuts documented with `shortcut:` comments

## Levels

- **lite** - Build what was asked, offer smaller options
- **full** - The rules above (default)
- **ultra** - Also question the request before building

## Commands

| Command | Effect |
|---------|--------|
| `/ponytail` | Toggle on at full level |
| `/ponytail lite` | Switch to lite level |
| `/ponytail full` | Switch to full level |
| `/ponytail ultra` | Switch to ultra level |
| `/ponytail off` | Turn off |
| `/ponytail review` | Review current diff like a senior dev |
| `/ponytail audit` | Audit the whole repo, rank fixes by importance |

This skill should be active for the whole session unless the user switches to normal mode.