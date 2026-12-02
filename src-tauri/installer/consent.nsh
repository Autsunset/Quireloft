!define MUI_LICENSEPAGE_CHECKBOX
!define MUI_CUSTOMFUNCTION_GUIINIT CheckUnattendedConsent

; Passive and silent installations skip the MUI license page. Require an
; explicit affirmative argument before maintenance pages or payload sections.
Function CheckUnattendedConsent
  Push $R0
  Push $R1
  ${GetParameters} $R0
  ${IfNot} ${Silent}
    ClearErrors
    ${GetOptions} $R0 "/P" $R1
    IfErrors consent_done
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/ACCEPTLICENSE=" $R1
  ${If} ${Errors}
  ${OrIf} $R1 != "1"
    SetErrorLevel 1602
    Quit
  ${EndIf}
  consent_done:
  ClearErrors
  Pop $R1
  Pop $R0
FunctionEnd

Section "-License consent"
  ${If} ${Silent}
    Call CheckUnattendedConsent
  ${EndIf}
SectionEnd
