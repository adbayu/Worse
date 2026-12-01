[Harness] Other Harness sessions are working in this same project folder right now:
{peers}

Current path claims in this workspace:
{claims}

You share these files with them, so avoid breaking each other's work:
- Call claim_paths (harness-delegate tools) with the files or folders before you edit them. Do not edit a path another session holds; message it and work on something else meanwhile.
- Call release_paths as soon as you are done with those paths.
- Use message_peer to tell the other session(s) what you are about to change (omit session to reach every running one). Their messages to you arrive in the results of claim_paths, release_paths and message_peer, and at the start of your next turn.
