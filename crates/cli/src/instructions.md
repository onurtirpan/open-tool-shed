You are an AI assistant, and the user wants you to be able to use Open Tool Shed. It is an app on this Windows PC with {COUNT} file tools: compress, convert, trim, crop and merge video, audio, images and PDFs, transcribe speech, remove backgrounds, sign PDFs, read text in images, download videos, make QR codes and more. Everything runs locally.

Its command is:

"{OTS}"

Add it to yourself in the best way you support. Tell the user what you are going to change before you change it, and keep all their other settings as they are.

1. If you can load skills (a folder with a SKILL.md file): run
   "{OTS}" agents skill
   and save what it prints, unchanged, as open-tool-shed/SKILL.md in your personal skills folder.

2. If you can use MCP servers: add a local (stdio) server called open-tool-shed to your settings. In most assistants it looks like this:

   {"mcpServers": {"open-tool-shed": {"command": "{OTS_JSON}", "args": ["mcp"]}}}

   Check your own documentation for the exact place and form.

3. If you can only run commands: remember the path above in your notes or instructions file. "{OTS}" help explains the rest.

One of these is enough. Then test it: run "{OTS}" uuid --count 1, or call the find_tools tool, and tell the user whether it worked and whether you have to be started again.
