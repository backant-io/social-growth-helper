# Start a post from a good post

A user finds a post that did well and starts an own draft from it with one click.

## Behaviors
- `Write from this` opens Write with the source post and three versions. It works for viral posts, search results, saved posts and the best posts of a profile.

## Drive
Command: `node .gate/gate.mjs verify drive discover`

| User action | Result that proves it |
|---|---|
| Viral posts: `Write from this` | Write shows `From @alice`, version 1 goes into the field |
| Library: search, save, `Write from this` | `Picked for you` has the post, Write shows `From @alicepark` |
| Profiles: `See what works`, `Read this profile`, `Write from this` | Write shows `From @alicepark` |
| Research: `Run research` | Formats that work now |

Evidence: `viral-posts`, `draft-from-a-viral-post`, `library`, `profiles`, `research`, `rust.txt`
Not driven: reading X, a real AI model.
