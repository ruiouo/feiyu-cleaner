# Changelog

English version. See [中文](CHANGELOG-zh.md).

This software is developed and maintained independently; earlier release history is no longer listed.

## v2.48.1

- Fixed an admin-mode scan that occasionally spun forever without producing a result: it used to wait indefinitely while opening the disk. It now reports "scan failed, try again later" instead of leaving the window spinning.
- The support window now has a GitHub entry. If this little tool helped you, a free star there helps other people find it.

## v2.48.0

- You can finally see the scan working: it used to be one faint line of tiny text with a number too small to notice, easy to mistake for a freeze. The "files looked at so far" count now sits big and bold in the middle, ticking away, with a moving stripe below it — obviously not stuck.
- The "Windows system" item in Deep clean no longer makes you wait: the list appears right after the scan, this item shows "Calculating size…" first, and the real size fills in a few seconds later instead of blocking for that dozen-plus seconds.
- Smoother scanning: the backend reports progress every 0.2 seconds, and the page used to redraw on every report — with a long list that actually slowed the scan. It now batches those redraws; the number still ticks and the scan is faster.
- When a scan is slow, it now tells you how to make it faster: if a scan takes over a minute, a hint appears at the top of the results saying "reopening as admin is much faster", and one click reopens with that right. It is not a popup and does not interrupt you; it shows once per session and can be dismissed.
- Scanning the C drive as administrator is now several times faster: it used to take two minutes and now finishes in seconds. The time it reports is fixed too — it used to say "3s" for a scan that really ran two minutes.
- The "Reopen as administrator" button in the title bar now says what it buys you: faster scans, and the ability to delete more of what ordinary rights cannot touch. It used to be a bare button, and plenty of people had no idea what changing identity would get them.

## v2.47.0

- When a move or delete fails, it now tells you the reason and what to do — for example "a program or background service is using it; close the relevant software (Office, antivirus, sync client) and try again" — instead of a raw system error you cannot act on.
- Removed the "one whole program or one folder counts as one item" note from the top right of the Deep clean and Move pages, for a cleaner page.

## v2.46.0

- Fixed scans stalling: one folder under Windows holds 54 thousand small files and took 25 seconds just to list, so the page sat there. It is now estimated in one go, and a whole C drive scan drops from minutes to half a minute.
- Fixed a long freeze after pressing Move: it used to recount the whole folder before starting, which on a big one cost another dozen seconds. It now uses the sizes the scan already measured.
- Fixed unremovable extra Office language packs: the whole Microsoft Office folder was treated as a system directory and greyed out. Now only the install root is locked, and language packs or component folders inside can be cleaned normally.

## v2.45.1

- Fixed scans freezing: on the C drive the page would sit on "walking files" and never finish. Progress reporting had two threads waiting on each other; that deadlock is gone.
- Deep clean and Move now share one scan: once either finishes, the other shows that same list instead of scanning again.

## v2.45.0

- The "Source code" row on the About page is now a real link that opens the project repository.

## v2.44.0

- The tip window is down to the essentials: retitled to "Buy the author a drink", the app blurb removed, and the invitation moved up under the title.

## v2.43.1

- The Alipay code was cropped slightly off-axis and came out looking squashed; both codes are now properly square.

## v2.43.0

- The tip window's dark background is a shade lighter instead of a slab of iron, and the QR code now sits on a soft rounded mat rather than a glaring white square on a dark field.
- The WeChat and Alipay codes are now identical in size and shape, both square bare codes.
- Other fixes: the green border left around the WeChat image is gone.

## v2.42.0

- The tip window no longer uses a see-through background. Under the glass theme the page text behind it bled through, leaving other people's words smeared around the QR code.
- The tip window's copy now reads as one clear statement: what this app is, why you might support it, and that donating changes nothing.

## v2.41.0

- The tip entry moved to the title bar, right next to Settings; tapping it opens both the WeChat and Alipay QR codes, whichever you prefer.
- The usage guide now covers Move — the feature has been on screen all along but was missing from the guide. "Large files" was also renamed to what the page is actually called now, Deep clean, and its description was rewritten to match how it really behaves.
- The author block on the About page is down to the credit itself, with a new Source code row that turns into a link once the repository exists (it reads "Not public yet" for now).

## v2.40.0

- The About page now has a "Who made this" block naming the author, ruiouo.
- The About page now has "Buy the author a coffee", which opens a WeChat payment QR code. It stays folded until you tap it, and not using it affects nothing.

## v2.39.1

- The Move page and Deep clean now cover exactly the same range: whatever Deep clean locks (the system folder, and a handful of system files at the root of the drive), Move locks too; everything else can be moved. Previously a file at the drive root such as `swapfile.sys` was locked in Deep clean but could be ticked on the Move page — the two pages now agree.

## v2.39.0

- Faster scans: on a normal (non-admin) launch, scanning the C drive dropped from over two minutes to under one. The admin path was already quicker and got faster too. The list it produces is exactly the same as before — nothing added, nothing lost.
- Move now lets you move anything: the "shared by every program" folder and the whole user folder, previously greyed out, are now selectable. They leave a pointer behind just the same, so the programs inside still find themselves. The only things still locked are the ones that would stop the machine booting — the Windows folder, recovery partitions and the recycle bin.

## v2.38.0

- The Move page now has what Deep clean has: a four-cell summary up top (how many items, how much can be moved, how much is ticked, how long the scan took) and a sort bar below it (by size / by longest unused). The two pages now read the same from top to bottom.
- Move scans can be stopped mid-way. A full scan takes about a minute, so picking the wrong drive no longer means sitting through it.

## v2.37.0

- The Move page no longer has the "programs / caches / data folders" switch. It opens straight onto one list that looks exactly like Deep clean — the same sections, the same big-versus-small folding. Tick what you want; no need to pick a category first.
- Anything already moved is still listed there with the one-press move-back, unchanged.

## v2.36.0

- On the Move page, anything that cannot be moved is now greyed out before you touch it, and hovering says why. No more ticking a box, pressing the button and being told a few seconds later that it will not work. The few places whose whole-folder move would make every program lose track of itself — system folders, the folder all software shares, the whole user folder — are never selectable, including through Select all.
- Fixed a blank page: with "Only safe to delete" on, if everything found on the drive is marked not recommended, the page stayed empty. It now says so outright and tells you how to bring those items back.
- Faster scanning: folders that never end up in the list are no longer walked file by file, and the results are completely unchanged.
- Other fixes: in "moved earlier", the count and the original location used to come out as placeholder text; they now read properly.

## v2.35.0

- The "Large files" section no longer dumps a hundred rows at once. Anything over 20MB is listed straight away; the small odds and ends are tucked behind one "N more" line you can open when you want. When you are after space, the few big ones are all you need.
- Fixed a mismatch between running as administrator and running normally: a small folder sitting on your Desktop or in Documents could be missed under administrator mode, so the two ways of starting the app now show the same list.
- Other fixes: shortcuts and system-made files on the Desktop and in Downloads no longer clutter the list, and items no longer appear twice.

## v2.34.0

- Move and Deep clean now share one scan. After a Deep clean scan, switching to Move shows that same list — no second wait. To start over, press "Scan again".
- The Move list is grouped exactly like Deep clean: games and apps, moved elsewhere, large files, caches, photos and documents; each section collapses and can be expanded.
- The "these folders are never touched" card is gone from Move, along with the "cannot delete" and "not recommended" badges. Apart from system folders (moving those bricks the machine), everything can be moved now.
- A program's own asset folders and chat-history folders are no longer skipped — a whole-folder move leaves a pointer so the program still finds it, and every single-file move is recorded and can be returned.

## v2.33.1

- The temporary lock file Word leaves behind (`~$…`, a hundred-odd bytes) no longer shows up under "Photos & documents".

## v2.33.0

- The "Moved elsewhere" rows can now be deleted. What you delete is only the pointer left at the old location — the data itself is on another drive, so not a byte is freed, and the matching program loses track of its own data. The confirmation says exactly that, and the choice is yours.
- Single files sitting loose in Desktop, Documents or Downloads are finally found. Only whole folders used to be collected, so the ebook on your desktop or the PDF in Downloads — not inside any subfolder — was invisible after a scan.
- The "Photos & documents" section is more accurate: a desktop folder full of program files no longer passes itself off as personal material, and ebook formats (epub, mobi, azw3, fb2, cbz) plus design files (psd, ai) are now recognised.
- The Move page now looks like Deep clean: the "system use, cannot delete" and "not recommended" badges are gone, since Move relocates rather than deletes — system folders still cannot be moved. The note about slower drives has also been removed.

## v2.32.2

- Loose files sitting at the top of a drive (system leftovers such as `DumpStack.log`) no longer appear under "Photos & documents".

## v2.32.1

- Fixed Deep clean freezing while scanning the C drive. When running as administrator the scan stopped dead — the page sat on "looking…" and never moved, leaving no choice but to close the app. It works again.

## v2.32.0

- The "Photos & documents" section now holds only your own material: Word, Excel, PowerPoint, PDF and TXT files, plus pictures and videos in all the common formats (including camera raw). Folders holding game data or source code no longer slip in.
- Deep clean has a new "Only safe to delete" switch. One press folds away everything marked "not recommended" — runtimes, shared components, your own data — leaving just what you can act on, with no need to read every badge. The button says how many rows it hid; press again to see them all.
- The Move page's description has been rewritten to state three things plainly: the scan is exactly the same as Deep clean; a pointer stays behind, so programs still open; moving to a slower drive reads that data at the slower drive's speed — it may feel slower, but nothing breaks, and you can move it back.
- Move no longer refuses files inside a program's asset or data folders. The old rule feared the program would stop showing them; as you asked, that restriction is gone — a folder move leaves a pointer behind, and a single-file move is recorded so it can be returned. Only two hard blocks remain: install folders each program registers for itself (moving those stops it from starting) and cloud placeholders that were never downloaded.

## v2.31.3

- Two rows are no longer listed by mistake. The template profile Windows copies for new accounts (`C:\Users\Default\...`) was showing up as your photos — deleting from there breaks the setup of future accounts, so it is skipped entirely. And a folder holding a few tool configs and source files was treated as video, because `.ts` is both a video format and a code file; it has been removed from the list.

## v2.31.2

- Anything under Documents, Desktop, Downloads, Pictures, Videos or Music now lands in "Photos & documents". It used to require the folder to be over half picture-and-document by size, so a project folder holding your assignment plus some reference images was pushed into "Large files" — you looked in the photos section, found nothing, and concluded the scan had missed it. Where you put something says more about your intent than what is inside it.

## v2.31.1

- "Moved elsewhere" is no longer flooded by dependency folders. Hundreds of internal links inside dev tools and front-end projects were listed as moved directories too — on one machine 2,500 of 2,511 rows were exactly that, burying the dozen that actually mattered. Dependency folders are now skipped as a whole.

## v2.31.0

- Your documents and photos are finally listed. A folder had to pass 200 MB to appear, yet personal material is small by nature — a whole assignment pack or a year of photos is often a few dozen megabytes — so the "photos and documents" section stayed empty and looked like the scanner had missed everything. Documents, Desktop, Downloads, Pictures, Videos and Music now qualify from 5 MB; on this machine that turned 0 items into 12. Software and caches keep the old threshold, so relaxing it does not flood the list with fragments.
- Deep clean and Move no longer each run their own scan. Switching to the other page picks up the result that was just produced, saving a full-disk sweep, and both pages show the same list instead of one having rows the other lacks. To force a fresh scan, press the scan button.
- Changing the drive in either page clears the previous drive's list, so you can no longer see a D-drive header while the selected rows are C-drive paths.

## v2.30.0

- The "caches" section of Deep clean finally catches all of them. It used to recognise only folders with "cache" in the name, yet the ones that actually take up space — Tencent, Microsoft, Kingsoft — have no such word anywhere, so they all landed in "large files". They are now placed by location instead: on the C drive the caches section went from 2 items / 2.3 GB to 24 items / 26.4 GB, and large files dropped from 45 items / 83.8 GB to 23 items / 59.8 GB.
- Game saves (the Minecraft folder, for one) are not offered as caches; deleting those loses progress for good.
- Software data in the caches section is now tagged "caches" rather than "my files", so the row no longer contradicts its own section header.

## v2.29.0

- Deep clean no longer misses the folders another tool moved to a different drive. When Tencent PC Manager or 360 moved your chat history, photos or documents away, only a pointer stayed behind — and that pointer used to be skipped entirely, so a dozen gigabytes of pictures simply were not in the list. They now appear under "Moved elsewhere", with the drive and folder they actually live in.
- Those rows cannot be selected: deleting the pointer frees no space and would leave the program unable to find its own data.
- Other fixes.

## v2.28.0

- The "games and apps" section of Deep clean now recognises far more of what is installed. Only programs sitting one folder below the drive used to show up; anything nested a level deeper inside a vendor folder — WeGame under Tencent, Douyin under ByteDance — was invisible. It now goes by the install location each program registers for itself, however deep that is.
- The same program no longer shows up several times. Things that merely live inside a platform's folder (a playtest build in a game library, a component the platform ships) used to inherit the platform's name and looked like three copies of one program; they now stand on their own.
- Shared folders that hold dozens of small programs (Microsoft runtimes, common components, system component caches) no longer take up a whole row; what is inside them stays listed under each program.
- Programs installed inside your user folder — the kind you just double-click to run, like VS Code or DeepSeek — were being treated as personal data and pushed into the large-files section. They are back under games and apps, with their name and icon.

## v2.27.0

- The Move page now explains that some locations are never touched — the install folders that games and programs register for themselves. Click "Show which" to see them one by one. Those folders hold game cutscenes, cinematics and pictures from your chats; move them and the program can no longer find them. A program folder itself can still be moved as a whole: the old location keeps a link, so the program opens as before.
- Fixed some locations that should have been protected but were missed. A few programs register their folder with an extra character around it, so the move feature did not recognise it. It now does.

## v2.26.0

- The Deep clean results now come in four sections: games and apps, large files, caches, and photos and documents. If you came to uninstall something, look at the first; to free space, the second; to find a photo, the last — no more scrolling one long list to work out what is what.
- A program is now shown by its real name and icon instead of a bare folder name. What used to read `Microsoft` now reads Office, with the same icon you see on the desktop, so you can tell at a glance which thing it is. Only when nothing matches does it fall back to the folder name and a generic icon.
- Each section can be collapsed on its own, and a long section shows the first ten items until you ask for the rest, so the page does not open as a wall of text.
- Items land in the right section more often now: small files sitting at the top of a drive are no longer called caches, and a program's own data folder is no longer listed as photos.

## v2.25.0

- Fixed a dropdown that showed only its first row. On the Deep clean page the drive list opened and you could see the first drive, but the rest was hidden behind the card below it, so there was no way to pick another drive. Every dropdown in the app now opens above whatever sits underneath it, and near the bottom of the window it opens upward instead of being cut off.

## v2.24.0

- Deep clean now scans one drive at a time. Sweeping every drive in one go took minutes, and you could not act on a half-finished list; it now shows the system drive first, and you switch drives in the top-right corner when you want another one.
- Move follows the same rule: one source drive at a time, same scan as Deep clean.

## v2.23.0

- Deep clean now deletes outright. It used to put everything in the app's own recycle area first, but that area is capped at 20 GB — a game of a few dozen gigabytes would not fit and simply failed with "recycle area is full". Even when it did fit, the files had only moved somewhere else, so no space was freed and uninstalling changed nothing. Space now comes back the moment the delete finishes.
- The confirmation dialog says this plainly: it is permanent, nothing goes to the recycle area, and it cannot be brought back — a whole program or game removed this way will not open again.

## v2.22.0

- The big-file page is now a deep clean: it sweeps every drive and lists what takes up the space the way you think about it — one game, one program, one folder — so an unused program can be removed in one go instead of hunting for its pieces.
- System folders are locked on every drive, not just C. Runtimes and drivers (Python, WebView2, redistributables) can still be removed but are marked as not recommended, since other programs stop working without them.
- Moving is its own tab now. It finds exactly the same things as deep clean, and moves them to another drive instead of deleting them.
- Chat records can be deleted. They are still marked in red and ask for one more confirmation, because they cannot be recovered.
- The junk page now says it plainly: no need to run it often, once after a long time without cleaning is enough.

## v2.21.2

- Full-drive scanning got a lot faster: the same scan of an entire C drive now takes about a second instead of a dozen, with exactly the same results.
- If something you moved was deleted on the other drive (say, cleaned up by hand), the list now says the original is missing instead of waiting for you to click Move back and fail.
- Single files can be moved back too. Before, a moved file left nothing behind and the app had no idea where it went; now each one is recorded, listed on the mover page, and can be returned to its original folder.

## v2.21.1

- If something was holding the original location during a move-back, it used to stop halfway and look like the data was gone. It now rolls back to the state before the move, so nothing is lost.
- Moving caches and app data finally shows progress: which item of how many, and how much has been copied, instead of an endless spinner.
- Free space on each drive now refreshes after a move, so the space warning above the list no longer works from stale numbers.

## v2.21.0

- The cache tab now says it outright: the original location keeps a link, so the browser or game reads from the new drive next time instead of downloading everything again.
- More caches can be moved: several graphics and video-decoding caches join the three browser folders, and the Steam client's web cache is now on the list too.
- New: Move everything back. Whatever you have moved is summarised in one strip at the top of the mover; one click returns all of it.
- Each row can also be returned on its own. Moved items stay in the list marked as moved, with a Move back button beside them.

## v2.20.0

- New tab: app data. Programs like QQ, WeChat and most games keep their index and their pictures in one folder, which used to mean the whole folder was off limits. It can now go to another drive with its index, and a link is left behind, so the program opens normally and no chat history or save is lost.
- Moved folders are marked as such, with a Move back button next to them. No need to hunt through the file manager.
- A folder cannot be selected while its program is running. A database being written copies as a broken database, so this is a hard block.

## v2.19.1

- Moving files no longer lists chat photos or the files people sent you. Those are tracked by the app itself, so moving them leaves a blank in the chat instead of freeing real space.
- The check behind that is broader now: if a folder holds the app's own records, it is left alone whatever the app is. Game saves, cloud-sync folders and installed software folders are kept out too.
- Fixed a case where a scan could come back empty: when a drive's root happened to contain a file of the same kind, the whole drive was treated as app data. That check now only runs on folders, never on the drive root itself.
- "Skipped N folders" can now be expanded to show exactly which ones, so you no longer wonder why your own folder is missing from the list.
- Graphics caches can be moved too. The pile games build up on this machine measured over 900 MB, and clearing it only makes the GPU recompute once, with no save data touched.

## v2.19.0

- A few messages used to show as gibberish, mostly the result text after a delete; they read as normal Chinese again.
- The floating paper-plane marker on the left is gone: there are only a few pages, so the tabs along the top are enough.
- The app is smaller: a handful of unused pictures and two unused libraries no longer ship with it.
- If a screen ever runs into trouble, the whole window used to go blank; now it says what happened and offers a reload button.

## v2.18.9

- The program's Properties sheet no longer shows someone else's company name: it reads ruiouo, and the copyright line is filled in.
- The footer of the setup wizard and the publisher listed under uninstall now both read ruiouo.
- A leftover download-channel notice was removed from the interface; its two links pointed nowhere.

## v2.18.8

- The remaining old icons are replaced: the smallest program images and the one shown in file properties are now the blue-haired fish.
- A stale key path in the packaging script is fixed, so a local release build no longer stops halfway.
- Re-checked the interface and the installer end to end; no trace of the old name is left.

## v2.18.7

- The installer artwork changed: the panel on the left and the strip along the top now show the blue-haired fish instead of the old green "C:".
- Two settings sections are gone: the Windows built-in tools shortcuts and the risk-level explainer, leaving the page tidier.
- Wording that said "C: drive" now says "disks", because cleaning and moving were never limited to C:.
- Copyright and author credit now read ruiouo.

## v2.18.6

- The installed build now reliably recognises that it was installed, so its data no longer risks landing in a folder that the uninstaller removes.
- Added a check that catches a wrong install-record lookup before it ships.

## v2.18.5

- The window now opens wider: the old 1100px default felt cramped on modern screens, so it now picks a size that suits your display and still fits above the taskbar on small laptops.
- Fixed a bug that made the window shrink a little every time: minimising it before closing used to save that tiny 14-pixel size as your preference, so the next launch opened as a sliver.
- Text is one step larger and easier to read.

## v2.18.4

- Large files now has a "move" tab: documents, photos and videos go from one drive to another, the old place frees up at once and nothing is lost. Before it starts you see three figures — how much is moving, how much room the target has left, how much the source will free — and if the target cannot hold it you are told how much is short right there, instead of after you press the button. You can stop halfway; whatever was not moved stays where it was.
- Browser and graphics caches can move too. Afterwards a doorway is left in the old spot, so the browser still opens normally and bookmarks and sign-ins are untouched. These ask once beforehand and say plainly that the program will still find it where it always looked.
- Some photos and videos are used by programs themselves, such as game cutscenes and CG art. Those folders are skipped whole and never touched, and you are told how many were skipped and which, so it never looks like the scan missed them. It checks again at the moment of moving, so software installed in between is caught as well.

## v2.18.3

- Renamed to Feiyu Cleaner, with a new icon and logo: the window is deep-sea blue and the background drifts slowly. The 82/100 machine score is gone from the header; the three drive cards now just show how much room is left.
- The interface is down to four things: junk cleanup, large files, chat app cleanup, and leftovers & caches. The first screen lays every feature out on one scrolling page, so more is visible without clicking. All four pages now open with the same row of four figures — found, can clean, picked, time taken — before their own lists, so switching tabs no longer feels like switching apps. The rows themselves match too: one checkbox size, an arrow that points right when closed and down when open, one colour per risk level, and the same look wherever something cannot be deleted. Deleting looks the same across pages as well: leftovers used to dim the whole window behind a dark overlay that blocked the title bar, and now it shows a thin progress bar at the bottom like the other two, with the list still there so you can see what is going.
- Three safety changes: "Select all" no longer ticks things you can't get back, such as the Recycle Bin and system caches, and reports whatever it skipped; risky items are unticked by default and named when skipped; the protected list is gone from leftovers, and before deleting only system folders are still held back.
- "Reopen as administrator" moved out of the corner into the title bar, with a line saying what stays undeletable without it. Settings also got a new shape: categories run across the top with one centred column below, the three unused entries (scan scope, where it came from, the note) and the glass switch are gone, and the first-launch explainer no longer appears.

## v2.18.2

- Fixed several low-contrast borders and labels in dark mode.
- Switching pages mid-scan no longer loses the results already found.
