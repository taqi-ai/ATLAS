; SPDX-License-Identifier: GPL-3.0-only
; Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
; Wording for the setup pages. Tauri includes this file before the pages are
; declared, so these definitions take effect.

; The publisher shown in the setup file's properties.
VIAddVersionKey "CompanyName" "KRNELL"

!define MUI_WELCOMEPAGE_TITLE "Welcome to ATLAS"
!define MUI_WELCOMEPAGE_TEXT "ATLAS shows what fills your drives, tidies files into folders you approve, sorts photos and videos into events and removes clutter safely.$\r$\n$\r$\nFree and open source, with no account and no tracking.$\r$\n$\r$\nClose ATLAS if it is running, then click Next."

; The licence page is the first page with a header, so these apply to it.
!define MUI_PAGE_HEADER_TEXT "Credit and licence"
!define MUI_PAGE_HEADER_SUBTEXT "ATLAS is free and open source."
!define MUI_LICENSEPAGE_TEXT_TOP "The credit terms and the GNU General Public License, version 3."
!define MUI_LICENSEPAGE_TEXT_BOTTOM "You do not need to accept this to use ATLAS. These terms apply if you share or change it."
!define MUI_LICENSEPAGE_BUTTON "&Next >"
