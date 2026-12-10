#!/usr/bin/env python3
"""gen-symbol-map.py - build sf-symbols-map.json: SF Symbol names -> open icon glyphs.

No SF Symbols artwork is used or shipped. Inputs (all MIT, fetched by install-fonts.sh or by hand,
pinned in ../fonts.lock):
  --phosphor DIR   @phosphor-icons/web package/src  (style.css per weight; same codepoint in all weights)
  --tabler DIR     @tabler/icons-webfont package/dist (tabler-icons.css, tabler-icons-filled.css)
  --names FILE     sf-symbols-typescript package/dist/index.d.ts: the third-party (MIT) list of SF
                   Symbol *names* (identifiers only). Used to enumerate names for coverage; only
                   names that resolve to an icon are written to the map.
  --out FILE       output JSON

Resolution order for one SF name (first hit wins; "how" is recorded per entry):
  curated  - the full name (minus .fill) is in CURATED below (written by hand; every target is
             machine-checked to exist in its icon set, ~120 common ones were checked visually)
  rule     - derived by naming rules: token translation (person->user, xmark->x, ...),
             containers (.circle/.square), .slash, .badge.plus/minus/checkmark/xmark,
             directions (.left/.right/.up/.down/.forward/.backward), numbers/letters in circles
  approx   - trailing modifiers dropped until the rest resolves (e.g. person.2.badge.gearshape -> users)
  (unmapped names are not written; the shim draws a placeholder and logs them)
Variant: a name with ".fill" uses Phosphor's Fill font, or Tabler's filled font when the icon has a
filled form (otherwise the outline, flagged fill_fallback).
"""
import argparse, json, re, sys, collections

ap = argparse.ArgumentParser()
ap.add_argument('--phosphor', required=True)
ap.add_argument('--tabler', required=True)
ap.add_argument('--names', required=True)
ap.add_argument('--out', required=True)
ap.add_argument('--stats', help='write coverage stats JSON here')
a = ap.parse_args()


def css(path, prefix):
    s = open(path, encoding='utf-8').read()
    return {m.group(1): int(m.group(2), 16)
            for m in re.finditer(prefix + r'([a-z0-9-]+):before\s*\{\s*content:\s*"\\([0-9a-f]+)"', s)}


PH = css(f'{a.phosphor}/regular/style.css', r'\.ph\.ph-')
PHF = css(f'{a.phosphor}/fill/style.css', r'\.ph-fill\.ph-')
TB = css(f'{a.tabler}/tabler-icons.css', r'\.ti-')
TBF = css(f'{a.tabler}/tabler-icons-filled.css', r'\.ti-')
src = open(a.names, encoding='utf-8').read()
NAMES = sorted(set(re.findall(r"\|\s*'([^']+)'", src)))
# first SF Symbols version a name appears in (the .d.ts groups names by version)
FIRST = {}
for ver, body in re.findall(r"export type SFSymbols(\d+_\d+)\s*=(.*?)(?=export type|\Z)", src, re.S):
    for n in re.findall(r"\|\s*'([^']+)'", body):
        FIRST.setdefault(n, ver.replace('_', '.'))

# ---- curated: SF name (without .fill) -> (phosphor, tabler); None = not in that set ----
C = {
 'plus': ('plus', 'plus'), 'minus': ('minus', 'minus'), 'xmark': ('x', 'x'), 'checkmark': ('check', 'check'),
 'multiply': ('x', 'x'), 'divide': ('divide', 'divide'), 'equal': ('equals', 'equal'), 'percent': ('percent', 'percentage'),
 'plusminus': ('plus-minus', 'exposure'), 'number': ('hash', 'hash'), 'at': ('at', 'at'),
 'trash': ('trash', 'trash'), 'trash.slash': ('trash-simple', 'trash-off'), 'xmark.bin': ('trash', 'trash-x'),
 'gear': ('gear', 'settings'), 'gearshape': ('gear-six', 'settings'), 'gearshape.2': ('gear-fine', 'settings-2'),
 'wrench': ('wrench', 'tool'), 'wrench.and.screwdriver': ('wrench', 'tools'), 'hammer': ('hammer', 'hammer'),
 'magnifyingglass': ('magnifying-glass', 'search'), 'plus.magnifyingglass': ('magnifying-glass-plus', 'zoom-in'),
 'minus.magnifyingglass': ('magnifying-glass-minus', 'zoom-out'), 'text.magnifyingglass': ('magnifying-glass', 'file-search'),
 'person': ('user', 'user'), 'person.2': ('users', 'users'), 'person.3': ('users-three', 'users-group'),
 'person.crop.circle': ('user-circle', 'user-circle'), 'person.circle': ('user-circle', 'user-circle'),
 'person.crop.square': ('user-square', 'user-square'), 'person.crop.rectangle': ('identification-card', 'id'),
 'person.badge.plus': ('user-plus', 'user-plus'), 'person.badge.minus': ('user-minus', 'user-minus'),
 'person.crop.circle.badge.plus': ('user-circle-plus', 'user-plus'), 'person.crop.circle.badge.checkmark': ('user-circle-check', 'user-check'),
 'person.crop.circle.badge.xmark': ('user-circle-minus', 'user-x'), 'person.fill.checkmark': ('user-check', 'user-check'),
 'person.fill.xmark': ('user-minus', 'user-x'), 'person.text.rectangle': ('identification-card', 'id'),
 'person.and.background.dotted': ('user-focus', 'user-scan'), 'person.wave.2': ('user-sound', 'user'),
 'house': ('house', 'home'), 'house.circle': ('house', 'home'), 'building': ('building', 'building'),
 'building.2': ('buildings', 'buildings'), 'building.columns': ('bank', 'building-bank'),
 'star': ('star', 'star'), 'star.leadinghalf.filled': ('star-half', 'star-half'), 'star.slash': ('star', 'star-off'),
 'star.circle': ('star', 'star'), 'sparkles': ('sparkle', 'sparkles'), 'sparkle': ('sparkle', 'sparkles'),
 'heart': ('heart', 'heart'), 'heart.slash': ('heart-break', 'heart-off'), 'heart.circle': ('heart', 'heart'),
 'heart.text.square': ('heart', 'heart'), 'bolt.heart': ('heartbeat', 'heartbeat'), 'waveform.path.ecg': ('heartbeat', 'activity-heartbeat'),
 'bookmark': ('bookmark-simple', 'bookmark'), 'bookmark.slash': ('bookmark-simple', 'bookmark-off'),
 'book': ('book-open', 'book'), 'book.closed': ('book', 'book-2'), 'books.vertical': ('books', 'books'),
 'text.book.closed': ('book', 'book-2'), 'magazine': ('newspaper', 'news'), 'newspaper': ('newspaper', 'news'),
 'bell': ('bell', 'bell'), 'bell.slash': ('bell-slash', 'bell-off'), 'bell.badge': ('bell-ringing', 'bell-ringing'),
 'bell.circle': ('bell', 'bell'), 'alarm': ('alarm', 'alarm'),
 'envelope': ('envelope', 'mail'), 'envelope.open': ('envelope-open', 'mail-opened'), 'envelope.badge': ('envelope-simple', 'mail'),
 'envelope.circle': ('envelope', 'mail'), 'mail': ('envelope', 'mail'), 'mail.stack': ('envelope', 'mails'),
 'paperplane': ('paper-plane-tilt', 'send'), 'paperplane.circle': ('paper-plane-tilt', 'send'),
 'tray': ('tray', 'inbox'), 'tray.full': ('tray', 'inbox'), 'tray.2': ('tray', 'inbox'),
 'tray.and.arrow.down': ('tray-arrow-down', 'inbox'), 'tray.and.arrow.up': ('tray-arrow-up', 'inbox'),
 'archivebox': ('archive', 'archive'), 'shippingbox': ('package', 'package'), 'cube': ('cube', 'cube'),
 'cube.box': ('package', 'box'), 'shippingbox.circle': ('package', 'package'),
 'folder': ('folder', 'folder'), 'folder.badge.plus': ('folder-plus', 'folder-plus'), 'folder.badge.minus': ('folder-minus', 'folder-minus'),
 'folder.circle': ('folder', 'folder'), 'folder.badge.person.crop': ('folder-user', 'folder'), 'questionmark.folder': ('folder', 'folder-question'),
 'doc': ('file', 'file'), 'doc.text': ('file-text', 'file-text'), 'doc.richtext': ('article', 'file-description'),
 'doc.on.doc': ('copy', 'copy'), 'doc.on.clipboard': ('clipboard', 'clipboard-copy'), 'clipboard': ('clipboard', 'clipboard'),
 'doc.plaintext': ('file-text', 'file-text'), 'doc.append': ('file-plus', 'file-plus'), 'doc.badge.plus': ('file-plus', 'file-plus'),
 'doc.zipper': ('file-zip', 'file-zip'), 'doc.text.magnifyingglass': ('file-magnifying-glass', 'file-search'),
 'doc.viewfinder': ('scan', 'scan'), 'doc.circle': ('file', 'file'), 'document': ('file', 'file'),
 'note': ('note', 'note'), 'note.text': ('note', 'note'), 'note.text.badge.plus': ('note-pencil', 'note'),
 'list.bullet': ('list-bullets', 'list'), 'list.number': ('list-numbers', 'list-numbers'), 'list.dash': ('list-dashes', 'list'),
 'list.bullet.rectangle': ('list-bullets', 'list-details'), 'list.bullet.indent': ('text-indent', 'indent-increase'),
 'list.triangle': ('list', 'list-tree'), 'checklist': ('list-checks', 'list-check'), 'list.bullet.clipboard': ('clipboard-text', 'clipboard-list'),
 'line.3.horizontal': ('list', 'menu-2'), 'line.horizontal.3': ('list', 'menu-2'), 'line.3.horizontal.decrease': ('funnel-simple', 'filter'),
 'line.horizontal.3.decrease': ('funnel-simple', 'filter'), 'line.3.horizontal.decrease.circle': ('funnel', 'filter'),
 'line.horizontal.3.decrease.circle': ('funnel', 'filter'), 'line.3.horizontal.circle': ('list', 'menu-2'),
 'slider.horizontal.3': ('sliders-horizontal', 'adjustments-horizontal'), 'slider.vertical.3': ('sliders', 'adjustments'),
 'slider.horizontal.below.rectangle': ('sliders-horizontal', 'adjustments-horizontal'),
 'ellipsis': ('dots-three', 'dots'), 'ellipsis.circle': ('dots-three-circle', 'dots-circle-horizontal'),
 'ellipsis.vertical': ('dots-three-vertical', 'dots-vertical'), 'ellipsis.rectangle': ('dots-three', 'dots'),
 'ellipsis.bubble': ('chat-circle-dots', 'message-dots'), 'ellipsis.message': ('chat-circle-dots', 'message-dots'),
 'square.and.arrow.up': ('export', 'share'), 'square.and.arrow.down': ('download-simple', 'download'),
 'square.and.arrow.up.on.square': ('export', 'share'), 'square.and.arrow.down.on.square': ('download-simple', 'download'),
 'square.and.pencil': ('note-pencil', 'edit'), 'square.and.at.rectangle': ('at', 'at'),
 'pencil': ('pencil-simple', 'pencil'), 'pencil.slash': ('pencil-slash', 'pencil-off'), 'pencil.line': ('pencil-line', 'pencil'),
 'pencil.tip': ('pen-nib', 'pencil'), 'pencil.and.outline': ('pencil-simple-line', 'pencil'), 'highlighter': ('highlighter', 'highlight'),
 'eraser': ('eraser', 'eraser'), 'scissors': ('scissors', 'scissors'), 'paintbrush': ('paint-brush', 'brush'),
 'paintbrush.pointed': ('paint-brush-broad', 'brush'), 'paintpalette': ('palette', 'palette'), 'eyedropper': ('eyedropper', 'color-picker'),
 'square.grid.2x2': ('squares-four', 'layout-grid'), 'square.grid.3x3': ('grid-nine', 'grid-3x3'), 'square.grid.3x2': ('grid-four', 'layout-grid'),
 'rectangle.grid.2x2': ('squares-four', 'layout-grid'), 'rectangle.grid.1x2': ('rows', 'layout-rows'), 'square.split.2x1': ('columns', 'layout-columns'),
 'rectangle.split.3x1': ('columns', 'columns-3'), 'square.stack': ('stack', 'stack'), 'square.stack.3d.up': ('stack', 'stack-2'),
 'rectangle.stack': ('cards', 'stack'), 'square.on.square': ('copy', 'copy'), 'plus.square.on.square': ('copy', 'copy-plus'),
 'rectangle.on.rectangle': ('copy-simple', 'copy'), 'sidebar.left': ('sidebar-simple', 'layout-sidebar'),
 'sidebar.right': ('sidebar-simple', 'layout-sidebar-right'), 'sidebar.leading': ('sidebar-simple', 'layout-sidebar'),
 'sidebar.trailing': ('sidebar-simple', 'layout-sidebar-right'), 'rectangle.portrait': ('rectangle', 'rectangle-vertical'),
 'square': ('square', 'square'), 'circle': ('circle', 'circle'), 'rectangle': ('rectangle', 'rectangle'), 'triangle': ('triangle', 'triangle'),
 'diamond': ('diamond', 'diamond'), 'octagon': ('octagon', 'octagon'), 'hexagon': ('hexagon', 'hexagon'), 'seal': ('seal', 'rosette'),
 'capsule': ('pill', 'pill'), 'oval': ('circle', 'oval'), 'shield': ('shield', 'shield'), 'pentagon': ('pentagon', 'pentagon'),
 'circle.dashed': ('circle-dashed', 'circle-dashed'), 'circle.lefthalf.filled': ('circle-half', 'circle-half'),
 'circle.righthalf.filled': ('circle-half', 'circle-half-2'), 'circle.circle': ('record', 'circle-dot'), 'smallcircle.filled.circle': ('record', 'circle-dot'),
 'largecircle.fill.circle': ('radio-button', 'circle-dot'), 'circlebadge': ('circle', 'point'), 'smallcircle.fill.circle': ('record', 'circle-dot'),
 'info': ('info', 'info-small'), 'info.circle': ('info', 'info-circle'), 'info.square': ('info', 'info-square'),
 'exclamationmark': ('exclamation-mark', 'exclamation-mark'), 'exclamationmark.triangle': ('warning', 'alert-triangle'),
 'exclamationmark.circle': ('warning-circle', 'alert-circle'), 'exclamationmark.octagon': ('warning-octagon', 'alert-octagon'),
 'exclamationmark.square': ('warning', 'alert-square'), 'exclamationmark.bubble': ('chat-circle', 'message-exclamation'),
 'exclamationmark.shield': ('shield-warning', 'shield-exclamation'), 'exclamationmark.2': ('exclamation-mark', 'exclamation-mark'),
 'questionmark': ('question-mark', 'question-mark'), 'questionmark.circle': ('question', 'help-circle'),
 'questionmark.square': ('question', 'help-square'), 'questionmark.diamond': ('question', 'help-hexagon'),
 'questionmark.bubble': ('chat-circle', 'message-question'), 'questionmark.app': ('question', 'help-square-rounded'),
 'xmark.circle': ('x-circle', 'circle-x'), 'xmark.square': ('x-square', 'square-x'), 'xmark.octagon': ('prohibit', 'octagon-off'),
 'xmark.seal': ('seal-warning', 'rosette'), 'xmark.shield': ('shield-slash', 'shield-x'), 'xmark.app': ('x-square', 'square-rounded-x'),
 'checkmark.circle': ('check-circle', 'circle-check'), 'checkmark.square': ('check-square', 'square-check'),
 'checkmark.seal': ('seal-check', 'rosette-discount-check'), 'checkmark.shield': ('shield-check', 'shield-check'),
 'checkmark.rectangle': ('check-square', 'square-check'), 'checkmark.bubble': ('chat-circle', 'message-check'),
 'checkmark.circle.badge.xmark': ('check-circle', 'circle-check'), 'checkmark.diamond': ('check', 'diamond'),
 'plus.circle': ('plus-circle', 'circle-plus'), 'plus.square': ('plus-square', 'square-plus'), 'plus.app': ('plus-square', 'square-rounded-plus'),
 'plus.rectangle': ('plus-square', 'square-plus'), 'plus.bubble': ('chat-circle', 'message-plus'), 'plus.diamond': ('plus', 'diamond'),
 'minus.circle': ('minus-circle', 'circle-minus'), 'minus.square': ('minus-square', 'square-minus'), 'minus.rectangle': ('minus-square', 'square-minus'),
 'nosign': ('prohibit', 'ban'), 'slash.circle': ('prohibit', 'circle-off'), 'xmark.circle.badge': ('x-circle', 'circle-x'),
 'arrow.clockwise': ('arrow-clockwise', 'rotate-clockwise'), 'arrow.counterclockwise': ('arrow-counter-clockwise', 'rotate'),
 'arrow.clockwise.circle': ('arrow-clockwise', 'rotate-clockwise-2'), 'arrow.counterclockwise.circle': ('arrow-counter-clockwise', 'rotate-2'),
 'arrow.triangle.2.circlepath': ('arrows-clockwise', 'refresh'), 'arrow.2.circlepath': ('arrows-clockwise', 'refresh'),
 'arrow.triangle.2.circlepath.circle': ('arrows-clockwise', 'refresh'), 'arrow.2.squarepath': ('repeat', 'repeat'),
 'arrow.uturn.left': ('arrow-u-up-left', 'arrow-back-up'), 'arrow.uturn.right': ('arrow-u-up-right', 'arrow-forward-up'),
 'arrow.uturn.backward': ('arrow-u-up-left', 'arrow-back-up'), 'arrow.uturn.forward': ('arrow-u-up-right', 'arrow-forward-up'),
 'arrow.uturn.up': ('arrow-u-left-up', 'arrow-back-up'), 'arrow.uturn.down': ('arrow-u-right-down', 'arrow-back'),
 'arrow.up.arrow.down': ('arrows-down-up', 'arrows-sort'), 'arrow.left.arrow.right': ('arrows-left-right', 'arrows-left-right'),
 'arrow.up.and.down': ('arrows-vertical', 'arrows-vertical'), 'arrow.left.and.right': ('arrows-horizontal', 'arrows-horizontal'),
 'arrow.up.left.and.arrow.down.right': ('arrows-out', 'arrows-maximize'), 'arrow.down.right.and.arrow.up.left': ('arrows-in', 'arrows-minimize'),
 'arrow.up.backward.and.arrow.down.forward': ('arrows-out', 'arrows-maximize'), 'arrow.down.forward.and.arrow.up.backward': ('arrows-in', 'arrows-minimize'),
 'arrow.up.left.and.down.right.and.arrow.up.right.and.down.left': ('arrows-out', 'arrows-maximize'),
 'arrow.up.right.square': ('arrow-square-out', 'external-link'), 'arrow.up.forward.square': ('arrow-square-out', 'external-link'),
 'arrow.up.right.circle': ('arrow-circle-up-right', 'circle-arrow-up-right'), 'arrow.up.forward.app': ('arrow-square-out', 'external-link'),
 'arrow.right.square': ('arrow-square-right', 'square-arrow-right'), 'arrow.left.square': ('arrow-square-left', 'square-arrow-left'),
 'arrow.down.circle': ('arrow-circle-down', 'circle-arrow-down'), 'arrow.up.circle': ('arrow-circle-up', 'circle-arrow-up'),
 'arrow.down.to.line': ('arrow-line-down', 'arrow-bar-to-down'), 'arrow.up.to.line': ('arrow-line-up', 'arrow-bar-to-up'),
 'arrow.down.doc': ('file-arrow-down', 'file-download'), 'arrow.up.doc': ('file-arrow-up', 'file-upload'),
 'arrow.down.app': ('download-simple', 'download'), 'icloud.and.arrow.down': ('cloud-arrow-down', 'cloud-download'),
 'icloud.and.arrow.up': ('cloud-arrow-up', 'cloud-upload'), 'icloud': ('cloud', 'cloud'), 'icloud.slash': ('cloud-slash', 'cloud-off'),
 'arrow.right.to.line': ('arrow-line-right', 'arrow-bar-to-right'), 'arrow.left.to.line': ('arrow-line-left', 'arrow-bar-to-left'),
 'arrow.turn.down.left': ('arrow-elbow-down-left', 'arrow-back'), 'arrow.turn.up.right': ('arrow-bend-up-right', 'corner-up-right'),
 'arrow.turn.up.left': ('arrow-bend-up-left', 'corner-up-left'), 'arrow.right.circle': ('arrow-circle-right', 'circle-arrow-right'),
 'arrow.left.circle': ('arrow-circle-left', 'circle-arrow-left'), 'arrow.forward.circle': ('arrow-circle-right', 'circle-arrow-right'),
 'arrow.backward.circle': ('arrow-circle-left', 'circle-arrow-left'), 'arrow.forward': ('arrow-right', 'arrow-right'),
 'arrow.backward': ('arrow-left', 'arrow-left'), 'arrow.right.arrow.left': ('arrows-left-right', 'arrows-exchange'),
 'arrow.up.and.down.circle': ('arrows-down-up', 'arrows-sort'), 'arrow.up.arrow.down.circle': ('arrows-down-up', 'arrows-sort'),
 'arrow.triangle.branch': ('git-branch', 'git-branch'), 'arrow.triangle.merge': ('git-merge', 'git-merge'),
 'arrow.triangle.swap': ('swap', 'switch-horizontal'), 'arrow.left.arrow.right.circle': ('arrows-left-right', 'arrows-exchange'),
 'arrow.right.doc.on.clipboard': ('clipboard', 'clipboard-copy'), 'arrowshape.turn.up.left': ('arrow-bend-up-left', 'arrow-back-up'),
 'arrowshape.turn.up.right': ('arrow-bend-up-right', 'arrow-forward-up'), 'arrowshape.turn.up.backward': ('arrow-bend-up-left', 'arrow-back-up'),
 'arrowshape.turn.up.forward': ('arrow-bend-up-right', 'arrow-forward-up'), 'arrowshape.turn.up.left.2': ('arrow-bend-double-up-left', 'arrow-back-up-double'),
 'arrowshape.left': ('arrow-fat-left', 'arrow-big-left'), 'arrowshape.right': ('arrow-fat-right', 'arrow-big-right'),
 'arrowshape.up': ('arrow-fat-up', 'arrow-big-up'), 'arrowshape.down': ('arrow-fat-down', 'arrow-big-down'),
 'arrowshape.backward': ('arrow-fat-left', 'arrow-big-left'), 'arrowshape.forward': ('arrow-fat-right', 'arrow-big-right'),
 'return': ('arrow-elbow-down-left', 'arrow-back'), 'return.left': ('arrow-elbow-down-left', 'arrow-back'),
 'arrow.down.left': ('arrow-down-left', 'arrow-down-left'), 'arrow.down.right': ('arrow-down-right', 'arrow-down-right'),
 'arrow.up.left': ('arrow-up-left', 'arrow-up-left'), 'arrow.up.right': ('arrow-up-right', 'arrow-up-right'),
 'arrow.up.forward': ('arrow-up-right', 'arrow-up-right'), 'arrow.up.backward': ('arrow-up-left', 'arrow-up-left'),
 'arrow.down.forward': ('arrow-down-right', 'arrow-down-right'), 'arrow.down.backward': ('arrow-down-left', 'arrow-down-left'),
 'chevron.up.chevron.down': ('caret-up-down', 'selector'), 'chevron.compact.down': ('caret-down', 'chevron-compact-down'),
 'chevron.compact.up': ('caret-up', 'chevron-compact-up'), 'chevron.compact.left': ('caret-left', 'chevron-compact-left'),
 'chevron.compact.right': ('caret-right', 'chevron-compact-right'), 'chevron.left.2': ('caret-double-left', 'chevrons-left'),
 'chevron.right.2': ('caret-double-right', 'chevrons-right'), 'chevron.up.2': ('caret-double-up', 'chevrons-up'),
 'chevron.down.2': ('caret-double-down', 'chevrons-down'), 'chevron.backward.2': ('caret-double-left', 'chevrons-left'),
 'chevron.forward.2': ('caret-double-right', 'chevrons-right'), 'chevron.left.forwardslash.chevron.right': ('code', 'code'),
 'chevron.left.slash.chevron.right': ('code', 'code'), 'curlybraces': ('brackets-curly', 'braces'), 'curlybraces.square': ('brackets-curly', 'braces'),
 'terminal': ('terminal-window', 'terminal-2'), 'apple.terminal': ('terminal-window', 'terminal-2'), 'command': ('command', 'command'),
 'option': ('option', 'option'), 'shift': ('arrow-fat-up', 'arrow-big-up'), 'control': ('caret-up', 'chevron-up'),
 'delete.left': ('backspace', 'backspace'), 'delete.backward': ('backspace', 'backspace'), 'delete.right': ('backspace', 'backspace'),
 'escape': ('x-square', 'square-x'), 'keyboard': ('keyboard', 'keyboard'), 'keyboard.chevron.compact.down': ('keyboard', 'keyboard-hide'),
 'eject': ('eject', 'player-eject'), 'power': ('power', 'power'), 'poweroff': ('power', 'power'), 'restart': ('arrow-clockwise', 'refresh'),
 'play': ('play', 'player-play'), 'pause': ('pause', 'player-pause'), 'stop': ('stop', 'player-stop'), 'record.circle': ('record', 'player-record'),
 'play.circle': ('play-circle', 'player-play'), 'pause.circle': ('pause-circle', 'player-pause'), 'stop.circle': ('stop-circle', 'player-stop'),
 'play.rectangle': ('monitor-play', 'player-play'), 'playpause': ('play-pause', 'player-play'), 'play.square': ('play', 'player-play'),
 'forward': ('fast-forward', 'player-track-next'), 'backward': ('rewind', 'player-track-prev'), 'forward.end': ('skip-forward', 'player-skip-forward'),
 'backward.end': ('skip-back', 'player-skip-back'), 'forward.frame': ('skip-forward', 'player-skip-forward'), 'backward.frame': ('skip-back', 'player-skip-back'),
 'forward.end.alt': ('skip-forward', 'player-skip-forward'), 'backward.end.alt': ('skip-back', 'player-skip-back'),
 'goforward': ('arrow-clockwise', 'rotate-clockwise'), 'gobackward': ('arrow-counter-clockwise', 'rotate'),
 'goforward.10': ('clock-clockwise', 'rotate-clockwise'), 'gobackward.10': ('clock-counter-clockwise', 'rotate'),
 'goforward.15': ('clock-clockwise', 'rotate-clockwise'), 'gobackward.15': ('clock-counter-clockwise', 'rotate'),
 'goforward.30': ('clock-clockwise', 'rotate-clockwise'), 'gobackward.30': ('clock-counter-clockwise', 'rotate'),
 'shuffle': ('shuffle', 'arrows-shuffle'), 'repeat': ('repeat', 'repeat'), 'repeat.1': ('repeat-once', 'repeat-once'),
 'infinity': ('infinity', 'infinity'), 'music.note': ('music-note', 'music'), 'music.note.list': ('playlist', 'playlist'),
 'music.mic': ('microphone-stage', 'microphone-2'), 'music.quarternote.3': ('music-notes', 'music'),
 'speaker': ('speaker-none', 'volume-3'), 'speaker.slash': ('speaker-x', 'volume-off'), 'speaker.wave.1': ('speaker-low', 'volume-2'),
 'speaker.wave.2': ('speaker-high', 'volume'), 'speaker.wave.3': ('speaker-high', 'volume'), 'speaker.zzz': ('speaker-slash', 'volume-off'),
 'speaker.plus': ('speaker-high', 'volume'), 'speaker.minus': ('speaker-low', 'volume-2'), 'hifispeaker': ('speaker-hifi', 'device-speaker'),
 'headphones': ('headphones', 'headphones'), 'airpods': ('headphones', 'headphones'), 'earbuds': ('headphones', 'headphones'),
 'mic': ('microphone', 'microphone'), 'mic.slash': ('microphone-slash', 'microphone-off'), 'mic.circle': ('microphone', 'microphone'),
 'waveform': ('waveform', 'wave-sine'), 'waveform.circle': ('waveform', 'wave-sine'), 'radio': ('radio', 'radio'),
 'video': ('video-camera', 'video'), 'video.slash': ('video-camera-slash', 'video-off'), 'video.circle': ('video-camera', 'video'),
 'video.badge.plus': ('video-camera', 'video-plus'), 'film': ('film-strip', 'movie'), 'film.stack': ('film-strip', 'movie'),
 'camera': ('camera', 'camera'), 'camera.circle': ('camera', 'camera'), 'camera.rotate': ('camera-rotate', 'camera-rotate'),
 'camera.viewfinder': ('scan', 'scan'), 'viewfinder': ('scan', 'scan'), 'qrcode': ('qr-code', 'qrcode'), 'qrcode.viewfinder': ('qr-code', 'scan'),
 'barcode': ('barcode', 'barcode'), 'barcode.viewfinder': ('barcode', 'barcode'),
 'photo': ('image', 'photo'), 'photo.on.rectangle': ('images', 'photo'), 'photo.stack': ('images', 'library-photo'),
 'photo.on.rectangle.angled': ('images', 'photo'), 'photo.circle': ('image', 'photo'), 'photo.badge.plus': ('image', 'photo-plus'),
 'photo.artframe': ('frame-corners', 'photo'), 'livephoto': ('aperture', 'live-photo'), 'camera.aperture': ('aperture', 'aperture'),
 'phone': ('phone', 'phone'), 'phone.circle': ('phone', 'phone'), 'phone.arrow.up.right': ('phone-outgoing', 'phone-outgoing'),
 'phone.arrow.down.left': ('phone-incoming', 'phone-incoming'), 'phone.down': ('phone-disconnect', 'phone-off'),
 'phone.badge.plus': ('phone-plus', 'phone-plus'), 'phone.connection': ('phone-call', 'phone-call'),
 'message': ('chat-circle', 'message-circle'), 'message.circle': ('chat-circle', 'message-circle'), 'bubble.left': ('chat-teardrop', 'message'),
 'bubble.right': ('chat-teardrop', 'message'), 'bubble.left.and.bubble.right': ('chats', 'messages'), 'bubble.middle.bottom': ('chat', 'message'),
 'bubble.left.and.text.bubble.right': ('chats-teardrop', 'messages'), 'text.bubble': ('chat-text', 'message-2'), 'quote.bubble': ('chat-centered-text', 'message-2'),
 'bubble': ('chat', 'message'), 'captions.bubble': ('chat-text', 'message-2'), 'quote.opening': ('quotes', 'quote'), 'quote.closing': ('quotes', 'quote'),
 'calendar': ('calendar-blank', 'calendar'), 'calendar.circle': ('calendar', 'calendar'), 'calendar.badge.plus': ('calendar-plus', 'calendar-plus'),
 'calendar.badge.clock': ('calendar', 'calendar-time'), 'calendar.day.timeline.left': ('calendar', 'calendar-event'),
 'clock': ('clock', 'clock'), 'clock.arrow.circlepath': ('clock-counter-clockwise', 'history'), 'clock.badge.checkmark': ('clock', 'clock-check'),
 'timer': ('timer', 'clock-hour-4'), 'stopwatch': ('timer', 'stopwatch'), 'hourglass': ('hourglass', 'hourglass'),
 'hourglass.bottomhalf.filled': ('hourglass-medium', 'hourglass-low'), 'deskclock': ('clock', 'clock'), 'alarm.waves.left.and.right': ('alarm', 'alarm'),
 'lock': ('lock', 'lock'), 'lock.open': ('lock-open', 'lock-open'), 'lock.circle': ('lock', 'lock'), 'lock.shield': ('shield-check', 'shield-lock'),
 'lock.slash': ('lock-open', 'lock-off'), 'lock.rotation': ('lock', 'lock'), 'lock.square': ('lock', 'lock-square'), 'key': ('key', 'key'),
 'key.horizontal': ('key', 'key'), 'person.badge.key': ('user', 'user'), 'faceid': ('scan-smiley', 'face-id'), 'touchid': ('fingerprint', 'fingerprint'),
 'eye': ('eye', 'eye'), 'eye.slash': ('eye-slash', 'eye-off'), 'eye.circle': ('eye', 'eye'), 'eyeglasses': ('eyeglasses', 'eyeglass'),
 'hand.thumbsup': ('thumbs-up', 'thumb-up'), 'hand.thumbsdown': ('thumbs-down', 'thumb-down'), 'hand.raised': ('hand-palm', 'hand-stop'),
 'hand.raised.slash': ('hand-palm', 'hand-off'), 'hand.wave': ('hand-waving', 'hand-stop'), 'hand.tap': ('hand-tap', 'hand-finger'),
 'hand.point.up.left': ('hand-pointing', 'hand-finger'), 'hand.point.right': ('hand-pointing', 'hand-finger-right'),
 'hand.draw': ('hand', 'writing-sign'), 'hands.clap': ('hands-clapping', 'hand-stop'), 'hands.sparkles': ('hands-clapping', 'hand-stop'),
 'cursorarrow': ('cursor', 'pointer'), 'cursorarrow.rays': ('cursor-click', 'click'), 'cursorarrow.click': ('cursor-click', 'click'),
 'pointer.arrow': ('cursor', 'pointer'), 'hand.point.up': ('hand-pointing', 'hand-finger'), 'cursorarrow.motionlines': ('cursor', 'pointer'),
 'cart': ('shopping-cart', 'shopping-cart'), 'cart.badge.plus': ('shopping-cart', 'shopping-cart-plus'), 'cart.badge.minus': ('shopping-cart', 'shopping-cart-minus'),
 'bag': ('handbag', 'shopping-bag'), 'bag.badge.plus': ('handbag', 'shopping-bag-plus'), 'basket': ('basket', 'basket'),
 'creditcard': ('credit-card', 'credit-card'), 'creditcard.circle': ('credit-card', 'credit-card'), 'giftcard': ('gift', 'gift-card'),
 'banknote': ('money', 'cash-banknote'), 'dollarsign': ('currency-dollar', 'currency-dollar'), 'dollarsign.circle': ('currency-circle-dollar', 'coin'),
 'eurosign': ('currency-eur', 'currency-euro'), 'eurosign.circle': ('currency-eur', 'currency-euro'), 'sterlingsign': ('currency-gbp', 'currency-pound'),
 'yensign': ('currency-jpy', 'currency-yen'), 'bitcoinsign': ('currency-btc', 'currency-bitcoin'), 'indianrupeesign': ('currency-inr', 'currency-rupee'),
 'wallet.pass': ('wallet', 'wallet'), 'wallet.bifold': ('wallet', 'wallet'), 'purchased': ('receipt', 'receipt'), 'receipt': ('receipt', 'receipt'),
 'tag': ('tag', 'tag'), 'tag.circle': ('tag', 'tag'), 'tag.slash': ('tag', 'tag-off'), 'gift': ('gift', 'gift'), 'storefront': ('storefront', 'building-store'),
 'chart.bar': ('chart-bar', 'chart-bar'), 'chart.bar.xaxis': ('chart-bar', 'chart-bar'), 'chart.pie': ('chart-pie', 'chart-pie'),
 'chart.line.uptrend.xyaxis': ('chart-line-up', 'chart-line'), 'chart.xyaxis.line': ('chart-line', 'chart-line'), 'chart.line.downtrend.xyaxis': ('chart-line-down', 'chart-line'),
 'chart.bar.doc.horizontal': ('chart-bar-horizontal', 'report-analytics'), 'chart.bar.fill': ('chart-bar', 'chart-bar'), 'chart.dots.scatter': ('chart-scatter', 'chart-dots'),
 'gauge': ('gauge', 'gauge'), 'gauge.medium': ('gauge', 'gauge'), 'gauge.with.dots.needle.33percent': ('gauge', 'gauge'), 'speedometer': ('gauge', 'gauge'),
 'map': ('map-trifold', 'map'), 'map.circle': ('map-trifold', 'map'), 'mappin': ('map-pin', 'map-pin'), 'mappin.circle': ('map-pin', 'map-pin'),
 'mappin.and.ellipse': ('map-pin-line', 'map-pin'), 'mappin.slash': ('map-pin', 'map-pin-off'), 'location': ('navigation-arrow', 'location'),
 'location.circle': ('navigation-arrow', 'location'), 'location.slash': ('navigation-arrow', 'location-off'), 'location.north': ('navigation-arrow', 'navigation'),
 'location.north.line': ('navigation-arrow', 'navigation'), 'safari': ('compass', 'compass'), 'compass.drawing': ('compass-tool', 'compass'),
 'globe': ('globe', 'world'), 'globe.americas': ('globe-hemisphere-west', 'world'), 'globe.europe.africa': ('globe-hemisphere-east', 'world'),
 'globe.asia.australia': ('globe-hemisphere-east', 'world'), 'network': ('network', 'network'), 'point.topleft.down.curvedto.point.bottomright.up': ('path', 'route'),
 'signpost.right': ('signpost', 'direction-sign'), 'car': ('car', 'car'), 'car.side': ('car-profile', 'car'), 'bus': ('bus', 'bus'),
 'tram': ('train', 'train'), 'train.side.front.car': ('train', 'train'), 'airplane': ('airplane', 'plane'), 'airplane.departure': ('airplane-takeoff', 'plane-departure'),
 'airplane.arrival': ('airplane-landing', 'plane-arrival'), 'bicycle': ('bicycle', 'bike'), 'scooter': ('scooter', 'scooter'), 'ferry': ('boat', 'ship'),
 'sailboat': ('sailboat', 'sailboat'), 'fuelpump': ('gas-pump', 'gas-station'), 'figure.walk': ('person-simple-walk', 'walk'),
 'figure.run': ('person-simple-run', 'run'), 'figure.wave': ('person', 'man'), 'figure.stand': ('person', 'man'), 'figure.roll': ('wheelchair', 'wheelchair'),
 'figure.2': ('users', 'users'), 'figure.and.child.holdinghands': ('users', 'friends'), 'figure.outdoor.cycle': ('person-simple-bike', 'bike'),
 'figure.pool.swim': ('person-simple-swim', 'swimming'), 'figure.yoga': ('person', 'yoga'), 'figure.strengthtraining.traditional': ('barbell', 'barbell'),
 'dumbbell': ('barbell', 'barbell'), 'sportscourt': ('basketball', 'ball-basketball'), 'soccerball': ('soccer-ball', 'ball-football'),
 'basketball': ('basketball', 'ball-basketball'), 'football': ('football', 'ball-american-football'), 'tennisball': ('tennis-ball', 'ball-tennis'),
 'trophy': ('trophy', 'trophy'), 'medal': ('medal', 'medal'), 'rosette': ('seal', 'rosette'), 'crown': ('crown', 'crown'), 'flag': ('flag', 'flag'),
 'flag.slash': ('flag', 'flag-off'), 'flag.checkered': ('flag-checkered', 'flag'), 'flag.circle': ('flag', 'flag'), 'pin': ('push-pin', 'pin'),
 'pin.slash': ('push-pin-slash', 'pinned-off'), 'pin.circle': ('push-pin', 'pin'), 'paperclip': ('paperclip', 'paperclip'), 'link': ('link', 'link'),
 'link.circle': ('link', 'link'), 'link.badge.plus': ('link', 'link-plus'), 'personalhotspot': ('link', 'access-point'),
 'wifi': ('wifi-high', 'wifi'), 'wifi.slash': ('wifi-slash', 'wifi-off'), 'wifi.exclamationmark': ('wifi-x', 'wifi-off'), 'wifi.circle': ('wifi-high', 'wifi'),
 'antenna.radiowaves.left.and.right': ('broadcast', 'antenna'), 'dot.radiowaves.left.and.right': ('broadcast', 'broadcast'),
 'dot.radiowaves.right': ('rss', 'rss'), 'dot.radiowaves.up.forward': ('rss', 'rss'), 'cellularbars': ('cell-signal-full', 'antenna-bars-5'),
 'airplayaudio': ('screencast', 'cast'), 'airplayvideo': ('screencast', 'cast'), 'airplay.audio': ('screencast', 'cast'), 'airplay.video': ('screencast', 'cast'),
 'bluetooth': ('bluetooth', 'bluetooth'), 'airtag': ('circle', 'circle'), 'sensor': ('broadcast', 'radar'),
 'battery.100': ('battery-full', 'battery-4'), 'battery.75': ('battery-high', 'battery-3'), 'battery.50': ('battery-medium', 'battery-2'),
 'battery.25': ('battery-low', 'battery-1'), 'battery.0': ('battery-empty', 'battery'), 'battery.100.bolt': ('battery-charging', 'battery-charging'),
 'battery.100percent': ('battery-full', 'battery-4'), 'battery.75percent': ('battery-high', 'battery-3'), 'battery.50percent': ('battery-medium', 'battery-2'),
 'battery.25percent': ('battery-low', 'battery-1'), 'battery.0percent': ('battery-empty', 'battery'), 'bolt': ('lightning', 'bolt'),
 'bolt.slash': ('lightning-slash', 'bolt-off'), 'bolt.circle': ('lightning', 'bolt'), 'bolt.car': ('car', 'car'), 'powerplug': ('plug', 'plug'),
 'lightbulb': ('lightbulb', 'bulb'), 'lightbulb.slash': ('lightbulb', 'bulb-off'), 'lightbulb.max': ('lightbulb-filament', 'bulb'),
 'flame': ('flame', 'flame'), 'drop': ('drop', 'droplet'), 'drop.degreesign': ('drop', 'droplet'), 'leaf': ('leaf', 'leaf'), 'tree': ('tree', 'tree'),
 'camera.macro': ('flower', 'flower'), 'pawprint': ('paw-print', 'paw'), 'hare': ('rabbit', 'rabbit'),
 'ant': ('bug', 'bug'), 'ladybug': ('bug', 'bug'), 'bird': ('bird', 'feather'), 'fish': ('fish', 'fish'), 'dog': ('dog', 'dog'), 'cat': ('cat', 'cat'),
 'sun.max': ('sun', 'sun'), 'sun.min': ('sun-dim', 'sun-low'), 'sun.horizon': ('sun-horizon', 'sunset'), 'sunrise': ('sun-horizon', 'sunrise'),
 'sunset': ('sun-horizon', 'sunset'), 'moon': ('moon', 'moon'), 'moon.stars': ('moon-stars', 'moon-stars'), 'moon.zzz': ('moon', 'zzz'),
 'moon.circle': ('moon', 'moon'), 'cloud': ('cloud', 'cloud'), 'cloud.rain': ('cloud-rain', 'cloud-rain'), 'cloud.sun': ('cloud-sun', 'cloud'),
 'cloud.bolt': ('cloud-lightning', 'cloud-storm'), 'cloud.snow': ('cloud-snow', 'cloud-snow'), 'cloud.fog': ('cloud-fog', 'cloud-fog'),
 'cloud.drizzle': ('cloud-rain', 'cloud-rain'), 'cloud.heavyrain': ('cloud-rain', 'cloud-rain'), 'cloud.moon': ('cloud-moon', 'moon'),
 'cloud.bolt.rain': ('cloud-lightning', 'cloud-storm'), 'cloud.sun.rain': ('cloud-rain', 'cloud-rain'), 'snowflake': ('snowflake', 'snowflake'),
 'wind': ('wind', 'wind'), 'tornado': ('tornado', 'tornado'), 'hurricane': ('tornado', 'tornado'), 'thermometer': ('thermometer', 'temperature'),
 'thermometer.medium': ('thermometer', 'temperature'), 'thermometer.sun': ('thermometer-hot', 'temperature-sun'), 'thermometer.snowflake': ('thermometer-cold', 'temperature-snow'),
 'umbrella': ('umbrella', 'umbrella'), 'sparkles.rectangle.stack': ('sparkle', 'sparkles'), 'rainbow': ('rainbow', 'rainbow'), 'mountain.2': ('mountains', 'mountain'),
 'tshirt': ('t-shirt', 'shirt'), 'eyeglasses.slash': ('eyeglasses', 'eyeglass-off'), 'graduationcap': ('graduation-cap', 'school'),
 'backpack': ('backpack', 'backpack'), 'studentdesk': ('student', 'school'), 'pencil.and.ruler': ('ruler', 'ruler-2'), 'ruler': ('ruler', 'ruler'),
 'stethoscope': ('stethoscope', 'stethoscope'), 'cross.case': ('first-aid-kit', 'first-aid-kit'), 'cross': ('cross', 'cross'), 'pills': ('pill', 'pill'),
 'syringe': ('syringe', 'vaccine'), 'bandage': ('bandaids', 'bandage'), 'brain': ('brain', 'brain'), 'brain.head.profile': ('brain', 'brain'), 'lungs': ('heartbeat', 'lungs'),
 'bed.double': ('bed', 'bed'), 'sofa': ('couch', 'sofa'), 'lamp.desk': ('lamp', 'lamp'), 'chair': ('chair', 'armchair'), 'fork.knife': ('fork-knife', 'tools-kitchen-2'),
 'cup.and.saucer': ('coffee', 'cup'), 'mug': ('coffee', 'mug'), 'wineglass': ('wine', 'glass-full'), 'birthday.cake': ('cake', 'cake'), 'carrot': ('carrot', 'carrot'),
 'takeoutbag.and.cup.and.straw': ('hamburger', 'paper-bag'), 'frying.pan': ('cooking-pot', 'tools-kitchen'), 'refrigerator': ('cube', 'fridge'),
 'washer': ('washing-machine', 'wash-machine'), 'tv': ('television', 'device-tv'), 'appletv': ('television-simple', 'device-tv'), 'display': ('monitor', 'device-desktop'),
 'desktopcomputer': ('desktop', 'device-desktop'), 'laptopcomputer': ('laptop', 'device-laptop'), 'iphone': ('device-mobile', 'device-mobile'),
 'ipad': ('device-tablet', 'device-tablet'), 'ipad.landscape': ('device-tablet', 'device-tablet'), 'applewatch': ('watch', 'device-watch'),
 'iphone.gen1': ('device-mobile', 'device-mobile'), 'iphone.gen2': ('device-mobile', 'device-mobile'), 'iphone.gen3': ('device-mobile', 'device-mobile'),
 'iphone.homebutton': ('device-mobile', 'device-mobile'), 'iphone.radiowaves.left.and.right': ('device-mobile-speaker', 'device-mobile'),
 'macpro.gen3': ('desktop-tower', 'device-desktop'), 'macmini': ('hard-drives', 'device-desktop'), 'server.rack': ('hard-drives', 'server'),
 'xserve': ('hard-drives', 'server'), 'cpu': ('cpu', 'cpu'), 'memorychip': ('memory', 'cpu'), 'gamecontroller': ('game-controller', 'device-gamepad'),
 'printer': ('printer', 'printer'), 'scanner': ('scan', 'scan'), 'fax': ('printer', 'printer'), 'externaldrive': ('hard-drive', 'database'),
 'internaldrive': ('hard-drive', 'database'), 'opticaldiscdrive': ('disc', 'disc'), 'opticaldisc': ('disc', 'disc'), 'sdcard': ('sd-card', 'device-sd-card'),
 'simcard': ('sim-card', 'device-sim'), 'cylinder': ('database', 'database'), 'cylinder.split.1x2': ('database', 'database'),
 'externaldrive.connected.to.line.below': ('hard-drives', 'server'), 'externaldrive.badge.icloud': ('cloud', 'cloud'),
 'magsafe.batterypack': ('battery-full', 'battery'), 'cable.connector': ('plug', 'plug'), 'cable.coaxial': ('plug', 'plug'),
 'mouse': ('mouse', 'mouse'), 'computermouse': ('mouse', 'mouse'), 'magicmouse': ('mouse', 'mouse'), 'webcam': ('webcam', 'device-computer-camera'),
 'square.dashed': ('selection', 'square-dashed'), 'rectangle.dashed': ('selection', 'square-dashed'), 'crop': ('crop', 'crop'), 'crop.rotate': ('crop', 'crop'),
 'rotate.left': ('arrow-counter-clockwise', 'rotate'), 'rotate.right': ('arrow-clockwise', 'rotate-clockwise'), 'perspective': ('perspective', 'perspective'),
 'wand.and.stars': ('magic-wand', 'wand'), 'wand.and.rays': ('magic-wand', 'wand'), 'camera.filters': ('circles-three', 'filters'),
 'textformat': ('text-aa', 'typography'), 'textformat.size': ('text-aa', 'text-size'), 'textformat.alt': ('text-aa', 'typography'),
 'textformat.abc': ('text-aa', 'abc'), 'textformat.123': ('number-square-one', '123'), 'bold': ('text-b', 'bold'), 'italic': ('text-italic', 'italic'),
 'underline': ('text-underline', 'underline'), 'strikethrough': ('text-strikethrough', 'strikethrough'), 'text.alignleft': ('text-align-left', 'align-left'),
 'text.aligncenter': ('text-align-center', 'align-center'), 'text.alignright': ('text-align-right', 'align-right'), 'text.justify': ('text-align-justify', 'align-justified'),
 'text.justify.left': ('text-align-left', 'align-left'), 'text.quote': ('quotes', 'quote'), 'character': ('text-a-underline', 'letter-a'),
 'character.cursor.ibeam': ('cursor-text', 'cursor-text'), 'text.cursor': ('cursor-text', 'cursor-text'), 'textformat.characters': ('text-aa', 'typography'),
 'text.word.spacing': ('text-columns', 'spacing-horizontal'), 'paragraphsign': ('paragraph', 'pilcrow'), 'list.bullet.below.rectangle': ('list-bullets', 'list'),
 'increase.indent': ('text-indent', 'indent-increase'), 'decrease.indent': ('text-outdent', 'indent-decrease'),
 'sum': ('sigma', 'sum'), 'function': ('function', 'math-function'), 'x.squareroot': ('radical', 'square-root'), 'compass': ('compass', 'compass'),
 'die.face.5': ('dice-five', 'dice-5'), 'die.face.1': ('dice-one', 'dice-1'), 'die.face.6': ('dice-six', 'dice-6'), 'dice': ('dice-five', 'dice'),
 'puzzlepiece': ('puzzle-piece', 'puzzle'), 'puzzlepiece.extension': ('puzzle-piece', 'puzzle'), 'gamecontroller.circle': ('game-controller', 'device-gamepad'),
 'theatermasks': ('mask-happy', 'masks-theater'), 'ticket': ('ticket', 'ticket'), 'film.circle': ('film-strip', 'movie'), 'popcorn': ('popcorn', 'popcorn'),
 'party.popper': ('confetti', 'confetti'), 'balloon': ('balloon', 'balloon'), 'face.smiling': ('smiley', 'mood-smile'), 'face.dashed': ('smiley-blank', 'mood-empty'),
 'smiley': ('smiley', 'mood-smile'), 'face.smiling.inverse': ('smiley', 'mood-smile'), 'person.crop.circle.badge.questionmark': ('user-circle', 'user-question'),
 'person.crop.circle.badge.exclamationmark': ('user-circle', 'user-exclamation'), 'person.2.circle': ('users', 'users'),
 'person.3.sequence': ('users-three', 'users-group'), 'person.line.dotted.person': ('users', 'users'), 'person.crop.artframe': ('user-square', 'user-square'),
 'person.icloud': ('user', 'user'), 'person.bust': ('user', 'user'), 'person.wave.2.fill': ('user-sound', 'user'),
 'shield.lefthalf.filled': ('shield-checkered', 'shield-half'), 'shield.slash': ('shield-slash', 'shield-off'), 'shield.checkered': ('shield-checkered', 'shield-check'),
 'exclamationmark.lock': ('lock', 'lock-exclamation'), 'hand.raised.square': ('hand-palm', 'hand-stop'), 'hand.raised.circle': ('hand-palm', 'hand-stop'),
 'figure.child': ('baby', 'baby-carriage'), 'stroller': ('baby', 'baby-carriage'), 'atom': ('atom', 'atom'), 'testtube.2': ('test-tube', 'test-pipe'),
 'flask': ('flask', 'flask'), 'binoculars': ('binoculars', 'binoculars'), 'scope': ('crosshair', 'crosshair'), 'target': ('target', 'target'),
 'dot.scope': ('crosshair-simple', 'focus-2'), 'plus.viewfinder': ('crosshair', 'focus'), 'square.dashed.inset.filled': ('selection-inverse', 'square-dot'),
 'aqi.medium': ('wind', 'wind'), 'humidity': ('drop-half', 'droplet-half'), 'water.waves': ('waves', 'ripple'), 'bubbles.and.sparkles': ('sparkle', 'sparkles'),
 'house.lodge': ('house-line', 'home'), 'tent': ('tent', 'tent'), 'building.2.crop.circle': ('buildings', 'buildings'), 'map.fill': ('map-trifold', 'map'),
 'envelope.badge.shield.half.filled': ('envelope', 'mail'), 'square.and.arrow.down.fill': ('download-simple', 'download'),
 'square.and.arrow.up.fill': ('export', 'share'), 'square.and.arrow.up.circle': ('export', 'share'), 'arrow.down.circle.dotted': ('arrow-circle-down', 'circle-arrow-down'),
 'arrow.up.square': ('arrow-square-up', 'square-arrow-up'), 'arrow.down.square': ('arrow-square-down', 'square-arrow-down'),
 'icloud.circle': ('cloud', 'cloud'), 'cloud.circle': ('cloud', 'cloud'), 'externaldrive.badge.plus': ('hard-drive', 'database-plus'),
 'books.vertical.circle': ('books', 'books'), 'newspaper.circle': ('newspaper', 'news'), 'calendar.badge.exclamationmark': ('calendar', 'calendar-exclamation'),
 'app': ('square', 'app-window'), 'app.badge': ('app-window', 'app-window'), 'apps.iphone': ('squares-four', 'apps'), 'square.grid.2x2.fill': ('squares-four', 'layout-grid'),
 'rectangle.3.group': ('squares-four', 'layout-grid'), 'macwindow': ('app-window', 'app-window'), 'macwindow.on.rectangle': ('app-window', 'app-window'),
 'window.vertical.closed': ('app-window', 'app-window'), 'dock.rectangle': ('app-window', 'app-window'), 'menubar.rectangle': ('app-window', 'app-window'),
 'rectangle.inset.filled': ('rectangle', 'rectangle'), 'rectangle.and.pencil.and.ellipsis': ('textbox', 'forms'), 'character.textbox': ('textbox', 'forms'),
 'rectangle.and.text.magnifyingglass': ('magnifying-glass', 'search'), 'rectangle.portrait.and.arrow.right': ('sign-out', 'logout'),
 'rectangle.portrait.and.arrow.forward': ('sign-out', 'logout'), 'arrow.right.square.fill': ('sign-in', 'login'), 'rectangle.righthalf.inset.filled.arrow.right': ('sign-out', 'logout'),
 'iphone.and.arrow.forward': ('sign-out', 'logout'), 'person.crop.circle.badge.minus': ('user-circle-minus', 'user-minus'),
 'person.crop.circle.fill.badge.checkmark': ('user-circle-check', 'user-check'), 'figure.wave.circle': ('person', 'man'),
 'accessibility': ('person-arms-spread', 'accessible'), 'figure.arms.open': ('person-arms-spread', 'accessible'), 'ear': ('ear', 'ear'), 'nose': ('smiley', 'mood-smile'),
 'mouth': ('smiley', 'mood-smile'), 'hand.point.left': ('hand-pointing', 'hand-finger-left'), 'hand.point.down': ('hand-pointing', 'hand-finger-down'),
 'globe.badge.chevron.backward': ('globe', 'world'), 'network.badge.shield.half.filled': ('network', 'network'), 'lock.icloud': ('cloud', 'cloud-lock'),
 'square.and.arrow.down.on.square.fill': ('download-simple', 'download'), 'square.and.line.vertical.and.square': ('columns', 'layout-columns'),
 'arrow.up.bin': ('trash', 'trash'), 'xmark.bin.circle': ('trash', 'trash-x'), 'trash.circle': ('trash', 'trash'), 'trash.square': ('trash', 'trash'),
 'gearshape.circle': ('gear-six', 'settings'), 'gear.circle': ('gear', 'settings'), 'gear.badge': ('gear', 'settings'),
 'magnifyingglass.circle': ('magnifying-glass', 'search'), 'house.and.flag': ('house', 'home'), 'figure.walk.circle': ('person-simple-walk', 'walk'),
 'person.fill.questionmark': ('user', 'user-question'), 'square.and.pencil.circle': ('note-pencil', 'edit'), 'pencil.circle': ('pencil-circle', 'pencil'),
 'scribble': ('scribble-loop', 'scribble'), 'scribble.variable': ('scribble-loop', 'scribble'), 'lasso': ('lasso', 'lasso'), 'signature': ('signature', 'signature'),
 'hare.circle': ('rabbit', 'rabbit'), 'square.and.arrow.up.trianglebadge.exclamationmark': ('export', 'share'),
}
# per-token translations used by the naming rules: SF token -> (phosphor token, tabler token)
TOK = {
 'person': ('user', 'user'), 'xmark': ('x', 'x'), 'checkmark': ('check', 'check'), 'magnifyingglass': ('magnifying-glass', 'search'),
 'gearshape': ('gear-six', 'settings'), 'gear': ('gear', 'settings'), 'envelope': ('envelope', 'mail'), 'house': ('house', 'home'),
 'doc': ('file', 'file'), 'photo': ('image', 'photo'), 'bubble': ('chat', 'message'), 'message': ('chat-circle', 'message'),
 'mic': ('microphone', 'microphone'), 'speaker': ('speaker-high', 'volume'), 'video': ('video-camera', 'video'), 'play': ('play', 'player-play'),
 'pause': ('pause', 'player-pause'), 'stop': ('stop', 'player-stop'), 'chevron': ('caret', 'chevron'), 'bolt': ('lightning', 'bolt'),
 'cart': ('shopping-cart', 'shopping-cart'), 'creditcard': ('credit-card', 'credit-card'), 'location': ('navigation-arrow', 'location'),
 'mappin': ('map-pin', 'map-pin'), 'iphone': ('device-mobile', 'device-mobile'), 'desktopcomputer': ('desktop', 'device-desktop'),
 'laptopcomputer': ('laptop', 'device-laptop'), 'lightbulb': ('lightbulb', 'bulb'), 'drop': ('drop', 'droplet'), 'trash': ('trash', 'trash'),
 'calendar': ('calendar', 'calendar'), 'questionmark': ('question', 'question-mark'), 'exclamationmark': ('warning', 'exclamation'),
 'paperplane': ('paper-plane-tilt', 'send'), 'square.and.arrow.up': ('export', 'share'), 'globe': ('globe', 'world'), 'bookmark': ('bookmark-simple', 'bookmark'),
 'hand': ('hand', 'hand'), 'thumbsup': ('thumbs-up', 'thumb-up'), 'thumbsdown': ('thumbs-down', 'thumb-down'), 'tray': ('tray', 'inbox'),
 'pencil': ('pencil-simple', 'pencil'), 'figure': ('person', 'man'), 'cloud': ('cloud', 'cloud'), 'sun': ('sun', 'sun'), 'phone': ('phone', 'phone'),
 'folder': ('folder', 'folder'), 'lock': ('lock', 'lock'), 'heart': ('heart', 'heart'), 'star': ('star', 'star'), 'bell': ('bell', 'bell'),
 'arrow': ('arrow', 'arrow'), 'camera': ('camera', 'camera'), 'clock': ('clock', 'clock'), 'eye': ('eye', 'eye'), 'flag': ('flag', 'flag'),
 'tag': ('tag', 'tag'), 'link': ('link', 'link'), 'wifi': ('wifi-high', 'wifi'), 'battery': ('battery-full', 'battery'), 'key': ('key', 'key'),
 'plus': ('plus', 'plus'), 'minus': ('minus', 'minus'), 'info': ('info', 'info'), 'shield': ('shield', 'shield'), 'book': ('book', 'book'),
 'music': ('music-note', 'music'), 'film': ('film-strip', 'movie'), 'tv': ('television', 'device-tv'), 'car': ('car', 'car'), 'airplane': ('airplane', 'plane'),
 'bicycle': ('bicycle', 'bike'), 'cup': ('coffee', 'cup'), 'gift': ('gift', 'gift'), 'map': ('map-trifold', 'map'), 'printer': ('printer', 'printer'),
 'keyboard': ('keyboard', 'keyboard'), 'cube': ('cube', 'cube'), 'leaf': ('leaf', 'leaf'), 'flame': ('flame', 'flame'), 'moon': ('moon', 'moon'),
 'snowflake': ('snowflake', 'snowflake'), 'umbrella': ('umbrella', 'umbrella'), 'thermometer': ('thermometer', 'temperature'), 'trophy': ('trophy', 'trophy'),
 'crown': ('crown', 'crown'), 'pin': ('push-pin', 'pin'), 'paperclip': ('paperclip', 'paperclip'), 'scissors': ('scissors', 'scissors'),
 'archivebox': ('archive', 'archive'), 'shippingbox': ('package', 'package'), 'list': ('list', 'list'), 'square': ('square', 'square'), 'circle': ('circle', 'circle'),
}
DIRS = {'left': 'left', 'right': 'right', 'up': 'up', 'down': 'down', 'forward': 'right', 'backward': 'left'}
NUMW = ['zero', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine']


def exists(setname, icon, fill):
    if icon.endswith('-logo') or icon.startswith('brand-'):
        return False   # brand marks are not stand-ins for generic symbols
    if setname == 'ph':
        return icon in PH
    return icon in TB or (fill and icon in TBF)


def entry(setname, icon, fill, how, sf):
    e = {'set': 'phosphor' if setname == 'ph' else 'tabler', 'icon': icon, 'how': how}
    if setname == 'ph':
        e['cp'] = PH[icon]
        if fill:
            e['fill'] = True
    else:
        if fill and icon in TBF:
            e['fill'] = True; e['cp'] = TBF[icon]
        else:
            e['cp'] = TB[icon]
            if fill:
                e['fill_fallback'] = True   # no filled form in the set: outline drawn
    return e


def pick(cands, fill, how, sf):
    for setname, icon in cands:
        if icon and exists(setname, icon, fill):
            return entry(setname, icon, fill, how, sf)
    return None


def tr(tok, i):
    return TOK[tok][i] if tok in TOK else tok


def rule_candidates(base):
    """naming-rule candidates (set, icon) for an SF base name without .fill."""
    t = base.split('.')
    out = []
    # direct: dots -> dashes, and per-token translation
    for i, s in ((0, 'ph'), (1, 'tb')):
        out.append((s, '-'.join(t)))
        out.append((s, '-'.join(tr(x, i) for x in t)))
    # chevron/arrow + direction (+ container)
    if t[0] in ('chevron', 'arrow', 'arrowtriangle', 'arrowshape', 'triangle') and len(t) >= 2 and t[1] in DIRS:
        d = DIRS[t[1]]; rest = t[2:]
        ph0 = {'chevron': 'caret', 'arrow': 'arrow', 'arrowtriangle': 'caret', 'arrowshape': 'arrow-fat', 'triangle': 'caret'}[t[0]]
        tb0 = {'chevron': 'chevron', 'arrow': 'arrow', 'arrowtriangle': 'caret', 'arrowshape': 'arrow-big', 'triangle': 'triangle'}[t[0]]
        if not rest:
            out += [('ph', f'{ph0}-{d}'), ('tb', f'{tb0}-{d}')]
        elif rest[0] in ('circle', 'square') and len(rest) == 1:
            c = rest[0]
            out += [('ph', f'{ph0}-{c}-{d}'), ('tb', f'{c}-{tb0}-{d}'), ('tb', f'{c}-rounded-{tb0}-{d}')]
        elif rest[0] == 'to' and len(rest) > 1 and rest[1] == 'line':
            out += [('ph', f'arrow-line-{d}'), ('tb', f'arrow-bar-to-{d}')]
    # numbers / letters in containers: 1.circle, a.square
    if len(t) >= 2 and t[1] in ('circle', 'square'):
        c = t[1]
        if t[0].isdigit() and len(t[0]) == 1 and len(t) == 2:
            out += [('ph', f'number-{c}-{NUMW[int(t[0])]}'), ('tb', f'{c}-number-{t[0]}'), ('tb', f'{c}-rounded-number-{t[0]}'), ('ph', f'number-{NUMW[int(t[0])]}')]
        elif len(t[0]) == 1 and t[0].isalpha() and len(t) == 2:
            out += [('tb', f'{c}-letter-{t[0]}'), ('tb', f'letter-{t[0]}')]
    if len(t) == 1 and t[0].isdigit() and len(t[0]) == 1:
        out += [('ph', f'number-{NUMW[int(t[0])]}'), ('tb', f'number-{t[0]}')]
    # containers on a base: X.circle -> ph X-circle / tb circle-X
    if len(t) >= 2 and t[-1] in ('circle', 'square', 'app', 'rectangle'):
        b = '.'.join(t[:-1]); c = 'square' if t[-1] in ('app', 'rectangle') else t[-1]
        for i, s in ((0, 'ph'), (1, 'tb')):
            bt = '-'.join(tr(x, i) for x in t[:-1])
            if b in C and C[b][i]:
                bt = C[b][i]
            out.append((s, f'{bt}-{c}') if s == 'ph' else (s, f'{c}-{bt}'))
            out.append((s, f'{bt}-{c}') if s == 'tb' else (s, f'{c}-{bt}'))
    # .slash -> ph -slash / tb -off ; .badge.plus etc
    for mod, phs, tbs in (('slash', 'slash', 'off'), ('badge.plus', 'plus', 'plus'), ('badge.minus', 'minus', 'minus'),
                          ('badge.checkmark', 'check', 'check'), ('badge.xmark', 'x', 'x'), ('badge.clock', 'clock', 'clock'),
                          ('badge.exclamationmark', 'warning', 'exclamation'), ('badge.questionmark', 'question', 'question')):
        if base.endswith('.' + mod) and len(base) > len(mod) + 1:
            b = base[:-(len(mod) + 1)]
            for i, s, suf in ((0, 'ph', phs), (1, 'tb', tbs)):
                bt = C[b][i] if b in C and C[b][i] else '-'.join(tr(x, i) for x in b.split('.'))
                out.append((s, f'{bt}-{suf}'))
    return out


# script/locale variants of a symbol (e.g. 5.circle.ar = Arabic-Indic digits): drawn as the base
# symbol, recorded as approx because the glyph inside differs.
LOCALES = {'ar', 'hi', 'he', 'ja', 'ko', 'zh', 'th', 'mr', 'bn', 'gu', 'kn', 'ml', 'or', 'pa', 'ta', 'te', 'km', 'my', 'sat',
           'mni', 'el', 'ru', 'rtl', 'ltr', 'ne', 'sa', 'si', 'ug', 'ur', 'fa', 'ku', 'zh.traditional', 'traditional', 'el', 'uk'}
LEAD = {'arrow', 'arrows', 'chevron', 'arrowtriangle', 'arrowshape', 'plus', 'minus', 'xmark', 'checkmark', 'questionmark',
        'exclamationmark', 'square', 'circle', 'rectangle', 'and', 'on', 'dotted', 'trianglebadge', 'badge', 'slash'}


def resolve(sf):
    toks = sf.split('.')
    if len(toks) > 1 and toks[-1] in LOCALES:
        r = resolve('.'.join(toks[:-1]))
        if r:
            r = dict(r); r['how'] = 'approx'; r['via'] = r.get('via', '.'.join(toks[:-1]))
        return r
    fill = 'fill' in toks
    base = '.'.join(x for x in toks if x != 'fill')
    if base in C:
        ph, tb = C[base]
        r = pick([('ph', ph), ('tb', tb)], fill, 'curated', sf)
        if r:
            return r
    r = pick(rule_candidates(base), fill, 'rule', sf)
    if r:
        return r
    t = base.split('.')
    # approx 1: drop leading modifiers/directions ("arrow.down.heart" -> heart, "plus.bubble" -> bubble)
    k0 = 0
    while k0 < len(t) - 1 and (t[k0] in LEAD or t[k0] in DIRS or t[k0].isdigit()):
        k0 += 1
    if 0 < k0 < len(t) and t[0] in LEAD and t[k0] not in ('square', 'circle', 'rectangle', 'app'):
        b = '.'.join(t[k0:])
        r = pick([('ph', C[b][0]), ('tb', C[b][1])], fill, 'approx', sf) if b in C else pick(rule_candidates(b), fill, 'approx', sf)
        if r:
            r['via'] = b
            return r
    for k in range(len(t) - 1, 0, -1):          # approx 2: drop trailing tokens
        b = '.'.join(t[:k])
        if b in C:
            r = pick([('ph', C[b][0]), ('tb', C[b][1])], fill, 'approx', sf)
        else:
            r = pick(rule_candidates(b), fill, 'approx', sf)
        if r:
            r['via'] = b
            return r
    return None


symbols, stats, unmapped = {}, collections.Counter(), []
for n in NAMES:
    r = resolve(n)
    if r:
        symbols[n] = r; stats[r['how']] += 1
    else:
        stats['placeholder'] += 1; unmapped.append(n)
# sanity: every curated target exists in its set (catch typos)
bad = [(k, v) for k, v in C.items() if not ((v[0] and v[0] in PH) or (v[1] and (v[1] in TB or v[1] in TBF)))]
out = {
    'format': 1,
    'generated_by': 'runtime/fonts/symbols/gen-symbol-map.py',
    'sources': {
        'phosphor': {'package': '@phosphor-icons/web', 'license': 'MIT', 'icons': len(PH),
                     'fonts': {'thin': 'Phosphor-Thin.ttf', 'light': 'Phosphor-Light.ttf', 'regular': 'Phosphor.ttf',
                               'bold': 'Phosphor-Bold.ttf', 'fill': 'Phosphor-Fill.ttf'}},
        'tabler': {'package': '@tabler/icons-webfont', 'license': 'MIT', 'icons': len(TB), 'filled_icons': len(TBF),
                   'fonts': {'200': 'tabler-icons-200.ttf', '300': 'tabler-icons-300.ttf', '400': 'tabler-icons.ttf', 'filled': 'tabler-icons-filled.ttf'}},
        'names': {'package': 'sf-symbols-typescript', 'license': 'MIT', 'count': len(NAMES),
                  'note': 'symbol names only (identifiers) to enumerate coverage; no artwork'},
    },
    'stats': dict(stats, total=len(NAMES)),
    'symbols': symbols,
}
json.dump(out, open(a.out, 'w'), separators=(',', ':'), sort_keys=True)
if a.stats:
    json.dump({'stats': dict(stats, total=len(NAMES)), 'curated_bad': bad, 'unmapped_sample': unmapped[:200]},
              open(a.stats, 'w'), indent=1)
print('names', len(NAMES), dict(stats), 'curated entries', len(C), 'curated targets missing from both sets:', len(bad), file=sys.stderr)
for k, v in bad:
    print('  BAD curated', k, v, file=sys.stderr)
