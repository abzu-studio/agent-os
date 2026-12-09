-- Module "1password": the app in the tray, and its SSH agent for ssh and git.
hl.on("hyprland.start", function () hl.exec_cmd("1password --silent") end)
hl.env("SSH_AUTH_SOCK", os.getenv("HOME") .. "/.1password/agent.sock")
hl.bind("SUPER + SHIFT + Space", hl.dsp.exec_cmd("1password --quick-access"), { description = "1Password quick access" })
hl.bind("SUPER + SHIFT + P",     hl.dsp.exec_cmd("1password"), { description = "Open 1Password" })
