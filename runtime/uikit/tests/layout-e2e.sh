#!/usr/bin/env bash
# layout-e2e.sh <shots-dir> - Auto Layout (apps/uikit_layout.m): anchors with constants and
# multipliers, safe-area and margins guides, intrinsic sizes with hugging, UIStackView fillEqually /
# leading alignment / fill with hugging, visual format, and a constant change with layoutIfNeeded.
SHOTS=${1:-/tmp/uikit-shots}; . "$(dirname "$0")/lib-e2e.sh"
APP=$OUT/apps/UIKitLayout
KILL="/Volumes/SystemRoot$APP.app/UIKitLayou[t]"
e2e_kill "$KILL"
e2e_build "$APP" "$E2E_HERE/apps/uikit_layout.m" || exit 1
e2e_launch "$APP.app" /tmp/uikit_layout.log || exit 1
shot 110-layout
F() { grep "^FRAME $1 " $LOG | tail -1 | awk '{print $3, $4, $5, $6}'; } # x y w h of the last layout
read -r hx hy hw hh < <(F header); read -r bx by bw bh < <(F button); read -r fx fy fw fh < <(F half)
read -r sx sy sw sh < <(F square); read -r rx ry rw rh < <(F row)
read -r r0x r0y r0w r0h < <(F row0); read -r r1x r1y r1w r1h < <(F row1); read -r r2x r2y r2w r2h < <(F row2)
read -r cx cy cw ch < <(F column); read -r c0x c0y c0w c0h < <(F col0); read -r c1x c1y c1w c1h < <(F col1); read -r c2x c2y c2w c2h < <(F col2)
read -r ox oy ow oh < <(F form); read -r lx ly lw lh < <(F formLabel); read -r tx ty tw th < <(F formField)
read -r ux uy uw uh < <(F footer)
echo "header $hx $hy $hw $hh | button $bx $by $bw $bh | half $fx $fy $fw $fh | square $sx $sy $sw $sh | row $rx $ry $rw $rh"
echo "row items $r0x/$r0w $r1x/$r1w $r2x/$r2w | column $cx $cy $cw $ch | col $c0w $c1w $c2w | form $ox $oy $ow $oh label $lx $lw field $tx $tw | footer $ux $uy $uw $uh"
check "header: top = safe area + 20, leading/trailing = layout margins (16), height = intrinsic" '[ "$hx $hy $hw" = "16 20 358" ] && [ $hh -ge 25 ] && [ $hh -le 40 ]'
check "button: centred (x 95), width 200, height 50, 20 below the header" '[ "$bx $bw $bh" = "95 200 50" ] && [ $by = $((hy + hh + 20)) ]'
check "half: width = 0.5 x 390 = 195, height 40, at x 0, 20 below the button" '[ "$fx $fw $fh" = "0 195 40" ] && [ $fy = $((by + bh + 20)) ]'
check "square: width = 2 x half height = 80, square, trailing 20, centred on the half view" '[ "$sw $sh" = "80 80" ] && [ $((sx + sw)) = 370 ] && [ $((sy + sh / 2)) = $((fy + fh / 2)) ]'
check "fillEqually row: 3 equal items (+-1) with 10 pt spacing across 358 pt, height 44" '[ "$rx $rw $rh" = "16 358 44" ] && [ $((r1x - r0x - r0w)) -ge 9 ] && [ $((r1x - r0x - r0w)) -le 11 ] && [ $((r0w - r2w)) -le 1 ] && [ $((r2w - r0w)) -le 1 ] && [ $((r2x + r2w)) = 374 ]'
check "leading column: items at x 16 with their intrinsic widths, 8 pt apart, column hugs the widest" '[ $c0x = 16 ] && [ $c1x = 16 ] && [ $c0w -lt $c1w ] && [ $c2w -lt $c1w ] && [ $c1y = $((c0y + c0h + 8)) ] && [ $cw = $c1w ]'
check "fill form: label hugs its text (251), the text field stretches to the trailing margin" '[ $lx = 16 ] && [ $lw -lt 80 ] && [ $tx = $((lx + lw + 8)) ] && [ $((tx + tw)) = 374 ]'
check "visual format H:|-30-[footer]-30-| and V:[footer(24)]-20-|" '[ "$ux $uw $uh" = "30 330 24" ] && [ $((uy + uh)) = 730 ]'
check "pixels: the red half view and blue square are drawn where the solver put them" 'isred "$(px 110-layout $((fx + 20)) $((fy + 10)))" && isblue "$(px 110-layout $((sx + 40)) $((sy + 40)))"'
# Grow: constant 40 -> 80 inside an animation block + layoutIfNeeded
mark; tap $((bx + 100)) $((by + 25))
shot 111-layout-grown
check "Grow: layoutIfNeeded applies the new constant at once (half 80 high, square 160)" 'has "AFTER grow half height 80 square 160"'
read -r fx2 fy2 fw2 fh2 < <(F half); read -r rx2 ry2 rw2 rh2 < <(F row)
check "dependent views moved: the row is now below the 160 pt square" '[ $fh2 = 80 ] && [ $ry2 -gt $ry ]'
echo "-- app log (last layout):"; grep -E "^(FRAME|LAYOUT|AFTER|ACTION)" $LOG | tail -24
echo "layout e2e: $ok passed, $bad failed"
e2e_kill "$KILL"
[ $bad = 0 ]
