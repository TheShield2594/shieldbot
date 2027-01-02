# 0011: Editable email drafts

Date: 2027-01-02. Status: accepted.

- A Bot sends email by calling an app's tool. The approval card shows that call as an email: To, Cc, Bcc, subject, and message. The user can edit it before it goes out.
- The edit is made in `botd`'s app proxy, not in the harness. Only some harnesses let a hook change a tool call. All of them send app calls through the proxy.
- If a call then arrives that isn't the approved email, the proxy refuses it. The unedited version can't slip out.
- The Bot reads in the tool's answer what was really sent.
- `draft.rs` recognizes emails by the tool's name and fields, so it isn't tied to one mail app. If it can't tell where a part of the email belongs, the normal card shows instead.
- HTML emails show as text with the link addresses. Changing the message sends it as plain text. Changing only the people or subject keeps the formatting.

## Not covered

- Emails a Bot sends from a website or a script.
- Sending a draft that is already in the mailbox: the call only holds the draft's number.
