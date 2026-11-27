# Changelog

## Unreleased

### Added
- **The plugin.** One `.org` file per client in `org-clients.directory`
  (blank: `clients/` under `org.directory`). Adds the folder to org's agenda,
  a `Client` capture group with five templates that file into the client you
  pick, and a `Client` dashboard to org's agenda dispatcher. All of it is
  added to org's options, never written into yours, and follows the options
  when you change them.
