; autotest31: whom a fighter fights (plans/combat-ai.md step 0): changing
; target, and what one member of a side tells another.

; Who a's combat target is, among b and c.
String Function BOrC(Actor a, Actor b, Actor c)
    Actor t = a.GetCombatTarget()
    If t == None
        return "none"
    ElseIf t == b
        return "B"
    ElseIf t == c
        return "C"
    EndIf
    return Id(t)
EndFunction

; retarget: a level 1 fighter A fights B, 150 off; C, 500 off and held
; (SetDontMove), is in combat with A too. Pens 0-2: C hits A with our fire
; spell (by script) every 3 s; 3-5: C never hits; 6-8: C never hits, and B
; is taken away after 10 s. A's target read every 0.25 s for 30 s: each
; change with the time.
String Function TestRetarget()
    Actor[] a = new Actor[9]
    Actor[] b = new Actor[9]
    Actor[] c = new Actor[9]
    String[] target = new String[9]
    String[] changes = new String[9]
    Int i = 0
    While i < 9
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        b[i] = SpawnPen(LowFighterBase, i, 0.0, 50.0)
        c[i] = SpawnPen(LowFighterBase, i, 0.0, 400.0)
        Tough(a[i])
        Tough(b[i])
        Tough(c[i])
        c[i].SetDontMove(true)
        target[i] = "-"
        changes[i] = ""
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 9
        Fight(a[i], b[i])
        c[i].StartCombat(a[i])
        i += 1
    EndWhile
    Float t0 = Now()
    Float nextCast = 3.0
    Bool bGone = false
    While Now() - t0 < 30.0
        Float t = Now() - t0
        If t >= nextCast
            i = 0
            While i < 3
                WhFireSpell.Cast(c[i], a[i])
                i += 1
            EndWhile
            nextCast += 3.0
        EndIf
        If !bGone && t >= 10.0
            i = 6
            While i < 9
                b[i].StopCombat()
                Gone(b[i])
                changes[i] = changes[i] + " B gone@" + Num(t)
                i += 1
            EndWhile
            bGone = true
        EndIf
        i = 0
        While i < 9
            String now = BOrC(a[i], b[i], c[i])
            If now != target[i]
                target[i] = now
                changes[i] = changes[i] + " " + now + "@" + Num(t)
            EndIf
            i += 1
        EndWhile
        Utility.Wait(0.25)
    EndWhile
    String r = "A fights B (150 off); C (500 off, held) is in combat with A; A's target @s (30 s):\n"
    i = 0
    While i < 9
        String setup = "C's fire hits A every 3 s"
        If i >= 6
            setup = "C never hits, B taken away at 10 s"
        ElseIf i >= 3
            setup = "C never hits"
        EndIf
        r += "  pen " + i + " (" + setup + "):" + changes[i] + "; A " + Num(a[i].GetDistance(c[i])) + " from C at the end\n"
        i += 1
    EndWhile
    i = 0
    While i < 9
        a[i].StopCombat()
        c[i].StopCombat()
        Gone(a[i])
        Gone(c[i])
        If i < 6
            b[i].StopCombat()
            Gone(b[i])
        EndIf
        i += 1
    EndWhile
    SweepPens(IronSword)
    return r
EndFunction

; How y stands toward e: combat state, whether e is its target, distance.
String Function Stance(Actor y, Actor e)
    return "state " + y.GetCombatState() + ", targets E " + (y.GetCombatTarget() == e) + ", d " + Math.Floor(y.GetDistance(e))
EndFunction

; shared knowledge: Red fighters (Red is Green's enemy; assistance 0) X and
; Y, a Green fighter E. Round 1 (the other pens empty): X fights E in pen
; 4; Ys in pens 3 and 5 (walled off, no way through). Round 2: pens 0-2,
; X fights E, Y 500 off, idle; pens 6-8, Y and E alone, nobody fighting
; (Y's own detection, for comparison). Each Y's combat state read every
; 0.25 s for 25 s: when it first leaves 0, and when it first targets E.
String Function TestSharedKnowledge()
    String r = "Red X and Y, Green E (Red's enemy); Y's first combat state above 0 and first targeting E, s from the start (-1: never in 25 s):\n"
    Int round = 1
    While round <= 2
        Actor[] x = new Actor[9]
        Actor[] y = new Actor[9]
        Actor[] e = new Actor[9]
        Float[] stateAt = new Float[9]
        Float[] targetAt = new Float[9]
        Int[] firstState = new Int[9]
        Int i = 0
        While i < 9
            stateAt[i] = -1.0
            targetAt[i] = -1.0
            Bool fight = (round == 1 && i == 4) || (round == 2 && i < 3)
            Bool lone = (round == 1 && (i == 3 || i == 5)) || (round == 2 && i < 3) || (round == 2 && i >= 6)
            If fight
                x[i] = SpawnPen(RedFighterBase, i, 0.0, -100.0)
                e[i] = SpawnPen(GreenFighterBase, i, 0.0, 50.0)
                Tough(x[i])
                Tough(e[i])
            ElseIf round == 2 && i >= 6
                e[i] = SpawnPen(GreenFighterBase, i, 300.0, 300.0)
                Tough(e[i])
            EndIf
            If lone
                y[i] = SpawnPen(RedFighterBase, i, -300.0, -300.0)
                Tough(y[i])
            EndIf
            i += 1
        EndWhile
        Utility.Wait(1.0)
        i = 0
        While i < 9
            If x[i] != None
                Fight(x[i], e[i])
            EndIf
            i += 1
        EndWhile
        Float t0 = Now()
        While Now() - t0 < 25.0
            Float t = Now() - t0
            i = 0
            While i < 9
                Actor n = y[i]
                If n != None
                    If stateAt[i] < 0.0 && n.GetCombatState() > 0
                        stateAt[i] = t
                        firstState[i] = n.GetCombatState()
                    EndIf
                    If targetAt[i] < 0.0 && n.GetCombatTarget() != None
                        Actor fe = e[i]
                        If fe == None
                            fe = e[4]
                        EndIf
                        If n.GetCombatTarget() == fe
                            targetAt[i] = t
                        EndIf
                    EndIf
                EndIf
                i += 1
            EndWhile
            Utility.Wait(0.25)
        EndWhile
        i = 0
        While i < 9
            Actor n = y[i]
            If n != None
                String setup = "X fights E, Y 500 off"
                Actor fe = e[i]
                If round == 1
                    setup = "Y walled off, X fights E in pen 4"
                    fe = e[4]
                ElseIf i >= 6
                    setup = "Y and E alone"
                EndIf
                r += "  round " + round + " pen " + i + " (" + setup + "): state " + firstState[i] + " at " + Num(stateAt[i]) + ", targets E at " + Num(targetAt[i]) + "; at the end " + Stance(n, fe) + "\n"
            EndIf
            i += 1
        EndWhile
        i = 0
        While i < 9
            If x[i] != None
                x[i].StopCombat()
                Gone(x[i])
            EndIf
            If y[i] != None
                y[i].StopCombat()
                Gone(y[i])
            EndIf
            If e[i] != None
                e[i].StopCombat()
                Gone(e[i])
            EndIf
            i += 1
        EndWhile
        Utility.Wait(2.0)
        round += 1
    EndWhile
    SweepPens(IronSword)
    return r
EndFunction
