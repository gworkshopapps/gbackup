; GBackup setup for Windows (x64). For this person only, with no administrator rights, into
; %LOCALAPPDATA%\Programs\GBackup, where GBackup's own update can still replace the files.
; Built by scripts/package-windows.sh.      Silent: setup.exe /S      Silent uninstall: uninstall.exe /S
;
; Backups, settings (%APPDATA%) and passwords (Windows' credential store) are never touched, here or by the uninstaller.
; Over an unzipped copy: starting at login and the daily check move to the installed program.
; A running GBackup is never stopped: its files step aside (*.old), and the new ones are used the next time it opens.
Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh
!include LogicLib.nsh

!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\GBackup"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "GBackup"
BrandingText "GBackup ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\GBackup"
InstallDirRegKey HKCU "${UNKEY}" "InstallLocation"
RequestExecutionLevel user
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "GBackup"
VIAddVersionKey "FileDescription" "GBackup Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "GWorkshop"
VIAddVersionKey "LegalCopyright" "GWorkshop"
; The uninstaller is made in here, so it is signed from here.
!uninstfinalize 'sh "${SIGN}" "%1"' = 0

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDE}"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION OpenIt
; the "readme" tick box is NSIS's usual way to offer one more choice on the last page
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(SHORTCUT)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopShortcut
!define MUI_FINISHPAGE_LINK "From GWorkshop · gworkshop.app"
!define MUI_FINISHPAGE_LINK_LOCATION "https://gworkshop.app"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(KEEPS)"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "Italian"
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "Dutch"
!insertmacro MUI_LANGUAGE "Polish"
!insertmacro MUI_LANGUAGE "Turkish"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "Vietnamese"

LangString SHORTCUT ${LANG_ENGLISH} "Desktop shortcut"
LangString STILL_OPEN ${LANG_ENGLISH} "GBackup is still open. Let a backup that is running finish, choose $\"Quit GBackup$\" from its icon near the clock, then press Retry."
LangString KEEPS ${LANG_ENGLISH} "Only the program is removed. Your backups, settings and saved passwords stay."
LangString NOT_PLACED ${LANG_ENGLISH} "GBackup could not be put in place. Quit GBackup, then run this setup again."
LangString SHORTCUT ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString STILL_OPEN ${LANG_SPANISH} "GBackup sigue abierto. Deje que termine la copia en curso, elija «Salir de GBackup» en su icono junto al reloj y pulse Reintentar."
LangString KEEPS ${LANG_SPANISH} "Solo se quita el programa. Sus copias de seguridad, ajustes y contraseñas guardadas se conservan."
LangString NOT_PLACED ${LANG_SPANISH} "No se pudo instalar GBackup. Salga de GBackup y vuelva a ejecutar este instalador."
LangString SHORTCUT ${LANG_GERMAN} "Verknüpfung auf dem Desktop"
LangString STILL_OPEN ${LANG_GERMAN} "GBackup ist noch geöffnet. Lassen Sie eine laufende Sicherung fertig werden, wählen Sie „GBackup beenden“ am Symbol neben der Uhr und klicken Sie dann auf Wiederholen."
LangString KEEPS ${LANG_GERMAN} "Nur das Programm wird entfernt. Ihre Sicherungen, Einstellungen und gespeicherten Passwörter bleiben."
LangString NOT_PLACED ${LANG_GERMAN} "GBackup konnte nicht installiert werden. Beenden Sie GBackup und starten Sie dieses Setup erneut."
LangString SHORTCUT ${LANG_FRENCH} "Raccourci sur le bureau"
LangString STILL_OPEN ${LANG_FRENCH} "GBackup est encore ouvert. Laissez la sauvegarde en cours se terminer, choisissez « Quitter GBackup » depuis son icône près de l’horloge, puis cliquez sur Réessayer."
LangString KEEPS ${LANG_FRENCH} "Seul le programme est supprimé. Vos sauvegardes, réglages et mots de passe enregistrés restent."
LangString NOT_PLACED ${LANG_FRENCH} "GBackup n’a pas pu être installé. Quittez GBackup, puis relancez cette installation."
LangString SHORTCUT ${LANG_ITALIAN} "Collegamento sul desktop"
LangString STILL_OPEN ${LANG_ITALIAN} "GBackup è ancora aperto. Lascia terminare il backup in corso, scegli $\"Esci da GBackup$\" dalla sua icona vicino all’orologio, poi premi Riprova."
LangString KEEPS ${LANG_ITALIAN} "Viene rimosso solo il programma. I backup, le impostazioni e le password salvate restano."
LangString NOT_PLACED ${LANG_ITALIAN} "Impossibile installare GBackup. Esci da GBackup ed esegui di nuovo questa installazione."
LangString SHORTCUT ${LANG_PORTUGUESEBR} "Atalho na área de trabalho"
LangString STILL_OPEN ${LANG_PORTUGUESEBR} "O GBackup ainda está aberto. Deixe terminar o backup em andamento, escolha $\"Sair do GBackup$\" no ícone perto do relógio e clique em Repetir."
LangString KEEPS ${LANG_PORTUGUESEBR} "Só o programa é removido. Seus backups, ajustes e senhas salvas permanecem."
LangString NOT_PLACED ${LANG_PORTUGUESEBR} "Não foi possível instalar o GBackup. Saia do GBackup e execute este instalador de novo."
LangString SHORTCUT ${LANG_DUTCH} "Snelkoppeling op het bureaublad"
LangString STILL_OPEN ${LANG_DUTCH} "GBackup is nog open. Laat een lopende back-up afmaken, kies $\"GBackup afsluiten$\" bij het pictogram naast de klok en klik daarna op Opnieuw."
LangString KEEPS ${LANG_DUTCH} "Alleen het programma wordt verwijderd. Uw back-ups, instellingen en bewaarde wachtwoorden blijven."
LangString NOT_PLACED ${LANG_DUTCH} "GBackup kon niet worden geïnstalleerd. Sluit GBackup af en start deze installatie opnieuw."
LangString SHORTCUT ${LANG_POLISH} "Skrót na pulpicie"
LangString STILL_OPEN ${LANG_POLISH} "GBackup jest nadal otwarty. Poczekaj, aż trwająca kopia się zakończy, wybierz „Zakończ GBackup” z ikony obok zegara, a potem kliknij Ponów próbę."
LangString KEEPS ${LANG_POLISH} "Usuwany jest tylko program. Kopie zapasowe, ustawienia i zapisane hasła pozostają."
LangString NOT_PLACED ${LANG_POLISH} "Nie udało się zainstalować GBackup. Zakończ GBackup i uruchom ten instalator ponownie."
LangString SHORTCUT ${LANG_TURKISH} "Masaüstü kısayolu"
LangString STILL_OPEN ${LANG_TURKISH} "GBackup hâlâ açık. Süren yedeklemenin bitmesini bekleyin, saatin yanındaki simgesinden $\"GBackup'tan çık$\" seçin, sonra Yeniden Dene'ye basın."
LangString KEEPS ${LANG_TURKISH} "Yalnızca program kaldırılır. Yedekleriniz, ayarlarınız ve kayıtlı parolalarınız kalır."
LangString NOT_PLACED ${LANG_TURKISH} "GBackup kurulamadı. GBackup'tan çıkın ve bu kurulumu yeniden çalıştırın."
LangString SHORTCUT ${LANG_JAPANESE} "デスクトップのショートカット"
LangString STILL_OPEN ${LANG_JAPANESE} "GBackupがまだ開いています。実行中のバックアップが終わるのを待ち、時計の近くのアイコンから「GBackupを終了」を選んで、[再試行]を押してください。"
LangString KEEPS ${LANG_JAPANESE} "削除されるのはプログラムだけです。バックアップ、設定、保存したパスワードは残ります。"
LangString NOT_PLACED ${LANG_JAPANESE} "GBackupをインストールできませんでした。GBackupを終了してから、もう一度このセットアップを実行してください。"
LangString SHORTCUT ${LANG_SIMPCHINESE} "桌面快捷方式"
LangString STILL_OPEN ${LANG_SIMPCHINESE} "GBackup 仍在运行。请等待正在进行的备份完成，从时钟旁的图标中选择“退出 GBackup”，然后点击“重试”。"
LangString KEEPS ${LANG_SIMPCHINESE} "仅移除程序。您的备份、设置和已保存的密码都会保留。"
LangString NOT_PLACED ${LANG_SIMPCHINESE} "无法安装 GBackup。请退出 GBackup，然后重新运行此安装程序。"
LangString SHORTCUT ${LANG_KOREAN} "바탕 화면 바로 가기"
LangString STILL_OPEN ${LANG_KOREAN} "GBackup이 아직 열려 있습니다. 진행 중인 백업이 끝나면 시계 옆 아이콘에서 $\"GBackup 종료$\"를 선택한 다음 [다시 시도]를 누르세요."
LangString KEEPS ${LANG_KOREAN} "프로그램만 제거됩니다. 백업, 설정, 저장된 암호는 그대로 남습니다."
LangString NOT_PLACED ${LANG_KOREAN} "GBackup을 설치하지 못했습니다. GBackup을 종료한 다음 이 설치 프로그램을 다시 실행하세요."
LangString SHORTCUT ${LANG_VIETNAMESE} "Lối tắt trên màn hình"
LangString STILL_OPEN ${LANG_VIETNAMESE} "GBackup vẫn đang mở. Hãy để bản sao lưu đang chạy hoàn tất, chọn $\"Thoát GBackup$\" từ biểu tượng gần đồng hồ, rồi bấm Thử lại."
LangString KEEPS ${LANG_VIETNAMESE} "Chỉ chương trình bị gỡ. Các bản sao lưu, cài đặt và mật khẩu đã lưu vẫn còn."
LangString NOT_PLACED ${LANG_VIETNAMESE} "Không thể cài đặt GBackup. Hãy thoát GBackup rồi chạy lại trình cài đặt này."

Function DesktopShortcut
  CreateShortcut "$DESKTOP\GBackup.lnk" "$INSTDIR\GBackup-App.exe"
FunctionEnd

; An older GBackup that is still open would only show itself, so it has to be quit first.
Function OpenIt
  again:
  nsExec::Exec '"$INSTDIR\gbackup.exe" setup open'
  Pop $0
  ${If} $0 == 1
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(STILL_OPEN)" IDRETRY again
    Return
  ${EndIf}
  Exec '"$INSTDIR\GBackup-App.exe"'
FunctionEnd

; Written beside the old one first, so a full disk leaves the old one as it was.
!macro Place FILE
  File "/oname=${FILE}.new" "${SRC}/${FILE}"
  IfErrors not_placed
  System::Call 'kernel32::GetTickCount()i.r1'
  Rename "$INSTDIR\${FILE}" "$INSTDIR\${FILE}.$1.old"
  ClearErrors
  Rename "$INSTDIR\${FILE}.new" "$INSTDIR\${FILE}"
  IfErrors not_placed
!macroend

Section
  SetOutPath "$INSTDIR"
  Delete "$INSTDIR\*.old"
  ClearErrors
  SetOverwrite try
  !insertmacro Place "GBackup-App.exe"
  !insertmacro Place "gbackup.exe"
  !insertmacro Place "LICENSE"
  !insertmacro Place "THIRD_PARTY.md"
  Goto placed
  not_placed:
    Delete "$INSTDIR\*.new"
    MessageBox MB_OK|MB_ICONSTOP "$(NOT_PLACED)" /SD IDOK
    SetErrorLevel 2
    Quit
  placed:
  Delete "$INSTDIR\*.old"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\GBackup.lnk" "$INSTDIR\GBackup-App.exe"
  ReadRegStr $0 HKCU "${UNKEY}" "DisplayVersion"
  ${If} ${Silent}       ; no last page to tick: on the first time, and one taken away stays away
  ${AndIf} $0 == ""
    Call DesktopShortcut
  ${EndIf}
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "GBackup"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "GWorkshop"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\GBackup-App.exe"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "URLInfoAbout" "https://gbackupapp.com"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  ; Starting at login: only if the person had it on, with another copy or before an uninstall.
  ReadRegStr $0 HKCU "${RUNKEY}" "GBackup"
  ReadRegStr $1 HKCU "Software\GBackup" "StartAtLogin"
  ${If} "$0$1" != ""
    WriteRegStr HKCU "${RUNKEY}" "GBackup" '"$INSTDIR\GBackup-App.exe" --hidden'
  ${EndIf}
  DeleteRegKey HKCU "Software\GBackup"
  nsExec::Exec '"$INSTDIR\gbackup.exe" setup installed'
  Pop $0
SectionEnd

Section "Uninstall"
  ; A program that runs cannot be opened for writing, nor deleted once it has stepped aside.
  check:
  Delete "$INSTDIR\*.old"
  IfFileExists "$INSTDIR\*.old" open
  ClearErrors
  FileOpen $0 "$INSTDIR\GBackup-App.exe" a
  FileClose $0
  FileOpen $0 "$INSTDIR\gbackup.exe" a
  FileClose $0
  IfErrors open closed
  open:
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(STILL_OPEN)" /SD IDCANCEL IDRETRY check
    SetErrorLevel 1
    Quit
  closed:
  nsExec::Exec '"$INSTDIR\gbackup.exe" setup removed'
  Pop $0
  ReadRegStr $0 HKCU "${RUNKEY}" "GBackup"
  ${If} $0 == '"$INSTDIR\GBackup-App.exe" --hidden'
    DeleteRegValue HKCU "${RUNKEY}" "GBackup"
    WriteRegStr HKCU "Software\GBackup" "StartAtLogin" "1"  ; for a GBackup installed again later
  ${EndIf}
  Delete "$INSTDIR\GBackup-App.exe"
  Delete "$INSTDIR\gbackup.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\GBackup.lnk"
  Delete "$DESKTOP\GBackup.lnk"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\io.gworkshop.gbackup"  ; name and icon of its notifications
SectionEnd
