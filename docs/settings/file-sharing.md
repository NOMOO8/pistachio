# Projects & file sharing

Where the files of [shared projects](../general.md#shared-projects) are kept: on a device of
your own, or in your Google Drive.

On your devices
: This computer and each saved [SSH connection](ssh-connections.md), as a card: whether file
  sharing runs there (a green light) or is paused, where its files are kept, and the projects
  you share from it. File sharing on an SSH host is read while the host is connected; a host
  that isn't says so, with the projects you share from it. Click this computer to open the folder
  its shared files are kept in. **Refresh** asks every place again.

  Click a host to open its file sharing. Opening it connects (without prompts), and its light
  shows how that goes; if it can't connect, a red box says so, with **Open SSH connections**,
  where the reason is. The card shows whether file sharing runs there and its version, where its
  files are kept, and a row for each project you share from it (its people and files). A row's
  bin stops sharing that project: it is deleted from the device for everyone, and stays on this
  computer as a local project. **Manage** has **Pause file sharing** (the people in its projects
  can't sync until you choose **Resume file sharing**) and **Remove file sharing from
  device…**, which deletes it there with the files it keeps (a folder you chose outside
  `~/.pistachio/fileshare` is kept); its projects stay on this computer as local projects.
  Removing asks first. Below the card, **Start file sharing upon device start** starts it again
  after the device restarts.

Google Drive
: The Google account shared projects in Drive sync through, centered under the title. Signed
  out, it says what the account is for, with **Sign in with Google** below; signed in, the
  account's initials, name and email, with **Use another account** and **Sign out**. A copy of
  Pistachio built without Google sign-in says so here.

To set up file sharing on a device, make a shared project: **New project** → **Shared** →
**Host file sharing locally**.
