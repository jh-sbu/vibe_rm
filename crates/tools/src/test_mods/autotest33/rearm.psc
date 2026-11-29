; autotest33 (plans/combat-ai.md step 0b), in the cube of 26 test pens:
; probes that tell candidate mechanisms apart, rather than timing one more
; case. Everything is timed by each actor's own logger (its events, as they
; come); this script only sets up and reports.

; Pages kept for the tests that only report a second page.
String RearmPage2 = ""
String SwingPage2 = ""
String RestorePage2 = ""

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

; rearm: the 2.8 s a disarmed fighter takes to draw a carried dagger
; (autotest30, 31, pens25, pens3d: 2.72 to 2.87 s, at any distance) may be
; a delay of its own, or the disarm's stagger and its recovery followed by
; an equip as soon as the fighter is free: CommonLibSSE-NG declares the
; disarm effect a StaggerEffect, and a fight starting with nothing in hand
; had the dagger out within 0.5 s (autotest31). A level 1 swordsman with a
; dagger carried fights one held by SetDontMove; at its first swing (its
; logger's weaponSwing) the sword is taken, five ways, each in five or six
; pens spread over the cube (mode = pen % 5):
; 0: our Disarm (the control);
; 1: UnequipItem, no stagger (the sword stays in its inventory);
; 2: RemoveItem, no stagger;
; 3: our stagger (a target-actor copy of StaggerAttackFFContact, magnitude
;    0.5), then RemoveItem 0.1 s on;
; 4: RemoveItem 0.5 s after a HitFrame (between swings, not at one).
; Per pen: the action, the sword's unequip and the next weapon's equip,
; with which, from its logger's mark; and the equip less the unequip.
String Function RearmMode(Int m)
    If m == 0
        return "disarm"
    ElseIf m == 1
        return "unequip"
    ElseIf m == 2
        return "remove"
    ElseIf m == 3
        return "stagger+remove"
    EndIf
    return "remove between swings"
EndFunction

String Function TestRearm()
    Actor[] a = new Actor[26]
    Actor[] o = new Actor[26]
    Int i = 0
    While i < 26
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        a[i].AddItem(Dagger, 1, true)
        Tough(a[i])
        Tough(o[i])
        o[i].SetDontMove(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        al.WatchSwings()
        al.MarkTimes()
        Int m = i % 5
        Spell s = OurDisarm
        If m == 3
            s = OurStagger
        EndIf
        al.ActOnSwing(m, s, o[i], IronSword)
        Fight(a[i], o[i])
        i += 1
    EndWhile
    Utility.Wait(30.0)
    String head = "a swordsman with a dagger, its sword taken at its first swing, fighting on against a held one; s from its logger's mark (Dagger #" + Dagger.GetFormID() + ", IronSword #" + IronSword.GetFormID() + "):\n"
    String r = head
    RearmPage2 = "(the rearm test's second page) " + head
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        String line = "  " + Where(i) + " " + RearmMode(i % 5) + ": " + al.Disarmed()
        If al.DisarmArmed() >= 0.0 && al.DisarmLost() >= 0.0
            line += "; armed " + Num(al.DisarmArmed() - al.DisarmLost()) + " after the loss"
        EndIf
        line += "; holds " + Id(a[i].GetEquippedWeapon(false)) + ", sword carried " + a[i].GetItemCount(IronSword) + "\n"
        If i < 13
            r += line
        Else
            RearmPage2 += line
        EndIf
        i += 1
    EndWhile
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

String Function TestRearmMore()
    return RearmPage2
EndFunction
