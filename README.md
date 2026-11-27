# lattice-org-clients-plugin

One org file per client, on [lattice](https://github.com/dhruvasagar/lattice)'s
org plugin. For anyone who keeps several clients' work in org: consultants,
freelancers, agencies, a fractional CTO.

A client is a `.org` file in one folder:

```
~/org/clients/        org-clients.directory
  acme.org            one client, one file
  globex.org
  archive/            finished clients; never scanned, never offered
```

This plugin adds that folder to org, so:

- **the ordinary agenda includes every client's tasks**, beside your own;
- **org's capture menu gains a `Client` group** (`e`), whose five templates
  (Task, Waiting on…, Meeting notes, Decision, Note) file into the client you
  pick, with a guess from the buffer you are in or the clock you are running;
- **org's agenda dispatcher gains a `Client` dashboard** (`e`): one client's
  overdue, this week, waiting, next and everything else.

There is no client list to keep and no "current client" to remember to
change. Everything here is added to org's options rather than written into
them: your own templates and agendas come first, a key you already use keeps
meaning yours, and `:describe-option org.capture-templates` shows what this
plugin added.

## Commands

| command | what it does |
|---|---|
| `:org-clients-onboard` | asks for the client's name and writes its file, `acme-corp.org` for "Acme Corp", with a heading each for Context, Meetings, Tasks, Decisions and Notes, then opens it. An existing client is never overwritten |
| `:org-clients-find` | picks a client and opens its file; the buffer you are in comes first when it is one |
| `:org-clients-archive` | asks, then moves this buffer's client (or one you pick) into `archive/`, where the agenda and the pickers no longer see it. Moving it back undoes it |

A client file is an ordinary org file: `#+FILETAGS: :client:` tags every
heading in it, it uses your own TODO keywords, and its file name is its
category in the agenda, so renaming the file renames the client.

## Options

| option | default | what it is |
|---|---|---|
| `org-clients.directory` | `~/org/clients` | where your clients live |
| `org-clients.key` | `e` | the client group's key in org's capture menu and agenda dispatcher |

**The folder must be inside `org.directory`**, because that is what org can
read. The default is inside org's default. If your `org.directory` is
somewhere else, set `org-clients.directory` too (`~/notes/clients` for
`org.directory = "~/notes"`); when the two disagree, `*messages*` says so.
The plugin's own write access, which onboarding uses, follows
`org-clients.directory` when lattice loads it, so restart lattice (or
`:plugin-reload org-clients`) after changing it.

## Building

```
cargo build --release --target wasm32-wasip2
```

The integration suite loads this component beside org in a real editor, so it
needs both built and a lattice checkout beside this one:

```
(cd ../lattice-org-plugin && cargo build --release --target wasm32-wasip2)
cp ../lattice/Cargo.lock integration/
(cd integration && cargo test)
```

Design: [`org-clients.md`](https://github.com/dhruvasagar/lattice/blob/main/docs/dev/architecture/org-clients.md)
in the lattice tree.
