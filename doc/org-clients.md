# Clients

One org file per client, built on org. For anyone who keeps several clients'
work in org: consultants, freelancers, agencies, a fractional CTO.

`<leader>e` opens the menu:

```
Clients · acme (this buffer)
  f  find client          a  dashboard
  c  capture…             o  onboard a client
  A  archive this client
```

## The model

A client is a `.org` file in `org-clients.directory` (`~/org/clients`):

```
~/org/clients/
  acme.org            one client, one file
  globex.org
  archive/            finished clients; never scanned, never offered
```

Onboarding writes the file from a skeleton: the client's name as its
`#+TITLE:`, `#+FILETAGS: :client:` (so every heading in it is tagged
`client`), and a heading each for Context, Meetings, Tasks, Decisions and
Notes. Everything about the client is in that one file: open it and fold.

The file's name is the client's category in the agenda, so renaming the file
renames the client. It uses your own TODO keywords. "Waiting on someone" is
the `:waiting:` tag.

There is no client list to keep and no "current client" to remember to
change. When something needs a client, it guesses from the buffer you are in,
then from the clock you are running, and shows you the guess. `c` in the
capture group picks another client.

## In org's agenda

Every client's tasks are in your ordinary agenda, beside your own: the
clients folder is added to `org.agenda-files`, without changing what you set
there. So a client task reaches your planning view when it has a date or is
priority A.

If undated client tasks crowd your Unscheduled section, keep them for the
dashboard with one line on that section of `org.agenda-sections`:

```toml
match = "-client"
```

The **dashboard** (`a` in the menu, or `e` in org's agenda dispatcher) is one
client's agenda: Overdue, This week, Waiting on others, Next (priority A) and
Everything else. `sf` in it switches to another client's file, as in any
agenda.

## Capturing

Org's capture menu (`<leader>oc`) gains a **Client** group, `e`, beside your
own templates:

| key | template | files under |
|---|---|---|
| `t` | Task | Tasks |
| `w` | Waiting on… (asks what, and who) | Tasks |
| `m` | Meeting notes (clocks in) | Meetings |
| `d` | Decision (context, options, outcome) | Decisions |
| `n` | Note | Notes |

The group's title shows which client it will file into and why ("this
buffer", "clocked in"). Clock in to a client's meeting, and the next capture,
made from anywhere, files into that client.

## Commands

| command | what it does |
|---|---|
| `:org-clients-onboard` | asks for a name and writes the client's file (`Acme Corp` becomes `acme-corp.org`), then opens it. An existing client is never overwritten |
| `:org-clients-find` | picks a client and opens its file |
| `:org-clients-archive` | asks, then moves this buffer's client (or one you pick) into `archive/`. A file with unsaved changes is refused |

## Options

| option | default | |
|---|---|---|
| `org-clients.directory` | `~/org/clients` | where your clients live. It must be inside `org.directory`, which is what org can read; when it is not, `*messages*` says so. Restart lattice after changing it, so onboarding can write there |
| `org-clients.key` | `e` | the Client group's key in org's capture menu and agenda dispatcher; change it when your own templates already use `e` |

Everything this adds to org is added to org's options rather than written
into them: your own templates and agendas come first, a key you already use
keeps meaning yours, and `:describe-option org.capture-templates` lists what
came from here. Unloading the plugin takes it all away.
