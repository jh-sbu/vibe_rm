; autotest34 (plans/combat-ai.md step 0b), in the cube of 26 test pens:
; autotest33's follow-up. Everything is timed by each actor's own logger
; (its events, and a short poll of its own graph variables); this script
; only sets up and reports.

; Pages kept for the tests that only report a later page.
String HoldPage2 = ""
String HoldPage3 = ""
String Hold2Page2 = ""
String Hold2Page3 = ""
String RestorePage2 = ""
String RestorePage3 = ""
String RestorePage4 = ""

; Pen i's slot in the cube: 0 to 26, the booth's (13) skipped.
Int Function Slot(Int i)
    If i >= 13
        return i + 1
    EndIf
    return i
EndFunction

; A pen's place: its layer (0 the bottom), row and column (0 to 2 from the
; south-west), and how far the player is from its centre.
String Function Where(Int i)
    Int k = Slot(i)
    return "pen " + i + " (" + (k / 9) + (k % 9 / 3) + (k % 3) + ", " + Math.Floor(Player.GetDistance(Pen(i))) + " off)"
EndFunction

String Function TestPensEnter()
    GoPens()
    return "in the booth: interior " + Player.IsInInterior() + "; pen 0 " + Num(Player.GetDistance(Pen(0))) + " off, pen 12 " + Num(Player.GetDistance(Pen(12))) + " off\n"
EndFunction

; hold: what the disarm holds the next weapon back with. autotest33: a
; fighter whose sword is taken by script has its carried dagger out
; 0.064 s after the loss, at a swing or between swings, and 0.1 s after
; our stagger (0.5) too; only our Disarm (VoiceDisarmEffect01's copy,
; magnitude 12) gives 2.73 s. The disarm's own stagger, if it staggers, or
; a hold of its own? The humanoid graph's stagger clips (staggerbehavior.hkx)
; blend over staggerMagnitude 0, 0.25, 0.5, 0.75 and 1, the 1HM ones
; 1.23, 1.57, 2.03, 2.47 and 3.13 s long, each raising staggerStop at its
; end; 0_master.hkx enters Stagger_State on staggerStart and keeps
; IsStaggering and bEquipOK variables. A level 1 swordsman with a dagger
; carried fights one held by SetDontMove; each case in pens spread over
; the cube. The logger's own poll (IsStaggering, bEquipOK) and events give
; the timeline from the action (VrmAt21ActorLog.WatchHold).
; Hold (k = i % 5):
; 0: our Disarm at its first swing (the control);
; 1: our stagger (0.5) at its first swing, no removal;
; 2: our stagger (0.5) at a swing, RemoveItem once the stagger shows;
; 3: our stagger (0.5) at a swing, RemoveItem once it has ended;
; 4: our strong stagger (0.9) at a swing, RemoveItem once it shows.
; Hold2 (k = i % 5):
; 0: our strong stagger (0.9) at a swing, no removal;
; 1: our strong stagger (0.9) at a swing, RemoveItem once it has ended;
; 2: our Disarm 0.5 s after a HitFrame (between swings: autotest27 had it
;    take nothing then);
; 3: our Disarm at a swing, no dagger carried (when does it act again?);
; 4: our Disarm at a swing, the graph's bNoStagger set first.
String Function HoldMode(Int test, Int k)
    If test == 1
        If k == 0
            return "disarm"
        ElseIf k == 1
            return "stagger"
        ElseIf k == 2
            return "stagger, take at its start"
        ElseIf k == 3
            return "stagger, take at its end"
        EndIf
        return "strong stagger, take at its start"
    EndIf
    If k == 0
        return "strong stagger"
    ElseIf k == 1
        return "strong stagger, take at its end"
    ElseIf k == 2
        return "disarm between swings"
    ElseIf k == 3
        return "disarm, no dagger"
    EndIf
    return "disarm, bNoStagger"
EndFunction

Spell Function HoldSpell(Int test, Int k)
    If test == 1
        If k == 0
            return OurDisarm
        ElseIf k == 4
            return OurStaggerStrong
        EndIf
        return OurStagger
    EndIf
    If k <= 1
        return OurStaggerStrong
    EndIf
    return OurDisarm
EndFunction

; The logger's ActOnSwing mode.
Int Function HoldAct(Int test, Int k)
    If test == 1
        If k == 2 || k == 4
            return 5
        ElseIf k == 3
            return 6
        EndIf
        return 0
    EndIf
    If k == 1
        return 6
    ElseIf k == 2
        return 7
    ElseIf k == 4
        return 8
    EndIf
    return 0
EndFunction

; Runs one hold test (1: Hold, 2: Hold2); its first page (pens 0-8), the
; second (9-17) and third (18-25) kept.
String Function RunHold(Int test)
    Actor[] a = new Actor[26]
    Actor[] o = new Actor[26]
    Int i = 0
    While i < 26
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        If !(test == 2 && i % 5 == 3)
            a[i].AddItem(Dagger, 1, true)
        EndIf
        Tough(a[i])
        Tough(o[i])
        o[i].SetDontMove(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        Int k = i % 5
        al.WatchSwings()
        al.MarkTimes()
        al.WatchHold(7.0)
        al.ActOnSwing(HoldAct(test, k), HoldSpell(test, k), o[i], IronSword)
        Fight(a[i], o[i])
        i += 1
    EndWhile
    Utility.Wait(22.0)
    String head = "a swordsman, a dagger carried, against a held one; s from the action (stag+/- IsStaggering, ok+/- bEquipOK, its poll; start/stop stagger events; take our RemoveItem; swing the next; Dagger #" + Dagger.GetFormID() + "):\n"
    If test == 2
        head = "(the second hold test) " + head
    EndIf
    String r = head
    String page2 = "(page 2) " + head
    String page3 = "(page 3) " + head
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        String line = "  " + Where(i) + " " + HoldMode(test, i % 5) + ": "
        If al.DisarmCast() < 0.0
            line += "no action"
        Else
            line += "at " + Num(al.DisarmCast()) + ": " + al.HoldLine()
            If al.DisarmArmed() >= 0.0 && al.DisarmLost() >= 0.0
                line += "; armed " + Num(al.DisarmArmed() - al.DisarmLost()) + " after the loss"
            EndIf
        EndIf
        line += "; holds " + Id(a[i].GetEquippedWeapon(false)) + "\n"
        If i < 9
            r += line
        ElseIf i < 18
            page2 += line
        Else
            page3 += line
        EndIf
        i += 1
    EndWhile
    If test == 1
        HoldPage2 = page2
        HoldPage3 = page3
    Else
        Hold2Page2 = page2
        Hold2Page3 = page3
    EndIf
    i = 0
    While i < 26
        a[i].StopCombat()
        o[i].StopCombat()
        Gone(a[i])
        Gone(o[i])
        i += 1
    EndWhile
    SweepPens(IronSword, 26)
    SweepPens(Dagger, 26)
    return r
EndFunction

String Function TestHold()
    return RunHold(1)
EndFunction

String Function TestHoldMore()
    return HoldPage2
EndFunction

String Function TestHoldLast()
    return HoldPage3
EndFunction

String Function TestHold2()
    return RunHold(2)
EndFunction

String Function TestHold2More()
    return Hold2Page2
EndFunction

String Function TestHold2Last()
    return Hold2Page3
EndFunction
