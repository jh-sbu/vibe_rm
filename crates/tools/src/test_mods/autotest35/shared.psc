; autotest35 (plans/combat-ai.md step 9), in the cube of 26 test pens:
; whether a side shares what it knows of an enemy. autotest31's
; SharedKnowledge round 2: a Red Y (assistance 0, so it never comes to an
; ally's aid) with an ally X fighting a Green E went straight to combat;
; alone with E, it searched first. But Y stood about 460 from E in the
; first case and 850 in the second, and could see and hear E in both.
; Here, each case in four or five pens (k = i % 6), Y placed at (-300,
; -300) from the pen's centre:
; 0: Y alone with E at (0, 50), 460 off (round 2's distance with X);
; 1: Y alone with E at (300, 300), 850 off (round 2's alone case);
; 2: X fights E at (300, 150) / (300, 300), Y 850 from E;
; 3: as 2, E invisible and restrained, set on by X only;
; 4: X fights D (a Red's neutral) at (300, 150) / (300, 300), E invisible
;    and restrained at (-300, 300), 600 from Y;
; 5: E invisible and restrained at (0, 50), alone with Y, 460 off.
; Each Y's combat state changes are logged by its own script
; (VrmAt21ActorLog.MarkTrail), with whom and the seconds from Y's
; placing; the fights start 1 s after.

String SharedPage2 = ""

; Pen i's slot in the cube: 0 to 26, the booth's (13) skipped.
Int Function Slot(Int i)
    If i >= 13
        return i + 1
    EndIf
    return i
EndFunction

; A pen's place: its layer, row and column, and how far the player is.
String Function Where(Int i)
    Int k = Slot(i)
    return "pen " + i + " (" + (k / 9) + (k % 9 / 3) + (k % 3) + ", " + Math.Floor(Player.GetDistance(Pen(i))) + " off)"
EndFunction

String Function TestPensEnter()
    GoPens()
    return "in the booth: interior " + Player.IsInInterior() + "; pen 0 " + Num(Player.GetDistance(Pen(0))) + " off, pen 12 " + Num(Player.GetDistance(Pen(12))) + " off\n"
EndFunction

String Function SharedCase(Int k)
    If k == 0
        return "alone, E 460 off"
    ElseIf k == 1
        return "alone, E 850 off"
    ElseIf k == 2
        return "X fights E, 850 off"
    ElseIf k == 3
        return "X fights unseen held E, 850 off"
    ElseIf k == 4
        return "X fights D; unseen held E 600 off"
    EndIf
    return "alone, unseen held E 460 off"
EndFunction

; Who a's combat target is, among e, x and d.
String Function Who(Actor a, Actor e, Actor x, Actor d)
    Actor t = a.GetCombatTarget()
    If t == None
        return "none"
    ElseIf t == e
        return "E"
    ElseIf t == x
        return "X"
    ElseIf t == d
        return "D"
    EndIf
    return Id(t)
EndFunction

; The distance between a and b, whole; -1 if either is gone.
Int Function Dist(Actor a, Actor b)
    If a == None || b == None
        return -1
    EndIf
    return Math.Floor(a.GetDistance(b))
EndFunction

String Function TestSharedKnowledge()
    Actor[] x = new Actor[26]
    Actor[] y = new Actor[26]
    Actor[] e = new Actor[26]
    Actor[] d = new Actor[26]
    Int i = 0
    While i < 26
        Int k = i % 6
        If k == 0 || k == 5
            e[i] = SpawnPen(GreenFighterBase, i, 0.0, 50.0)
        ElseIf k == 4
            e[i] = SpawnPen(GreenFighterBase, i, -300.0, 300.0)
        Else
            e[i] = SpawnPen(GreenFighterBase, i, 300.0, 300.0)
        EndIf
        Tough(e[i])
        If k == 2 || k == 3 || k == 4
            x[i] = SpawnPen(RedFighterBase, i, 300.0, 150.0)
            Tough(x[i])
        EndIf
        If k == 4
            d[i] = SpawnPen(LowFighterBase, i, 300.0, 300.0)
            Tough(d[i])
        EndIf
        If k >= 3
            e[i].SetRestrained(true)
            InvisibilitySpell.Cast(e[i], e[i])
        EndIf
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 26
        y[i] = SpawnPen(RedFighterLoggedBase, i, -300.0, -300.0)
        Tough(y[i])
        (y[i] as VrmAt21ActorLog).MarkTrail(e[i], x[i], d[i])
        i += 1
    EndWhile
    Float t0 = Now()
    Utility.Wait(1.0)
    i = 0
    While i < 26
        Int k = i % 6
        If k == 2
            Fight(x[i], e[i])
        ElseIf k == 3
            x[i].StartCombat(e[i])
        ElseIf k == 4
            Fight(x[i], d[i])
        EndIf
        i += 1
    EndWhile
    Float fights = Now() - t0
    Utility.Wait(11.0)
    ; The vanilla Invisibility lasts 30 s: cast again to cover the run.
    i = 0
    While i < 26
        If i % 6 >= 3
            InvisibilitySpell.Cast(e[i], e[i])
        EndIf
        i += 1
    EndWhile
    Utility.Wait(14.0)
    String head = "Red Y (assistance 0), Green E, Red X, neutral D; Y's combat states (state/whom@s from Y's placing; fights began at " + Num(fights) + "), then at the end:\n"
    String r = head
    String page2 = "(page 2) " + head
    i = 0
    While i < 26
        String line = "  " + Where(i) + " " + SharedCase(i % 6) + ": " + (y[i] as VrmAt21ActorLog).TrailLine() + "; end " + y[i].GetCombatState() + "/" + Who(y[i], e[i], x[i], d[i]) + ", d " + Dist(y[i], e[i])
        If x[i] != None
            line += "; X " + x[i].GetCombatState() + "/" + Who(x[i], e[i], x[i], d[i])
        EndIf
        line += "\n"
        If i < 13
            r += line
        Else
            page2 += line
        EndIf
        i += 1
    EndWhile
    SharedPage2 = page2
    i = 0
    While i < 26
        y[i].StopCombat()
        e[i].StopCombat()
        Gone(y[i])
        Gone(e[i])
        If x[i] != None
            x[i].StopCombat()
            Gone(x[i])
        EndIf
        If d[i] != None
            d[i].StopCombat()
            Gone(d[i])
        EndIf
        i += 1
    EndWhile
    SweepPens(IronSword, 26)
    return r
EndFunction

String Function TestSharedKnowledgeMore()
    return SharedPage2
EndFunction
