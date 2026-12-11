Install AiRC

This package requires Apple silicon and macOS 11 or later.

Drag AiRC.app onto Applications.

The application holds the airc command. Before AiRC first starts the daemon,
it installs the command at ~/.local/bin/airc.

If macOS says it cannot open AiRC

A build without a Developer ID signature and notarization is blocked the
first time it is opened. To open it:

1. Open AiRC from Applications. When macOS says it was not opened, click
   Done.
2. Open System Settings > Privacy & Security. Under Security, next to the
   message that AiRC was blocked, click Open Anyway, and confirm with your
   password or Touch ID.
3. Click Open in the next dialog. Later launches open without asking.

Or, in Terminal:

    xattr -dr com.apple.quarantine /Applications/AiRC.app

On macOS 14 and earlier, Control-clicking AiRC and choosing Open also works.

Updating an older installation

1. Quit AiRC.
2. Drag AiRC.app from this disk image onto Applications and choose Replace.
   An unsigned build is blocked again, and needs the same steps.
