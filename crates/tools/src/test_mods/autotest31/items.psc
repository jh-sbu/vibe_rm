; autotest31: potions in a fight (plans/combat-ai.md step 0). Skyrim.esm
; sets fCombatItemRestoreTimer 3 and iAICombatRestoreHealthPercentage 60;
; UESP says followers drink standard healing potions in a fight.

; The health fraction each pen's fighter starts from.
Float Function PotionFrom(Int i)
    If i == 0
        return 0.70
    ElseIf i == 1
        return 0.55
    ElseIf i == 2
        return 0.50
    ElseIf i == 3
        return 0.40
    ElseIf i == 4 || i == 6 || i == 7
        return 0.30
    EndIf
    return 0.15
EndFunction

; A level 1 fighter (400 health, HealRate 0) with three RestoreHealth01
; potions, hurt to: pens 0-5 0.70, 0.55, 0.50, 0.40, 0.30, 0.15 against a
; level 1 swordsman; 6: 0.30, out of combat; 7: 0.30 and 8: 0.15 against a
; restrained (SetRestrained) swordsman. Watched 40 s: each potion drunk
; (the count drops) with the time and the health fraction read before it;
; its spell casts from the logger.
String Function TestPotions()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    Int[] potions = new Int[9]
    Float[] last = new Float[9]
    String[] drinks = new String[9]
    Int i = 0
    While i < 9
        a[i] = SpawnPen(PotionFighterBase, i, 0.0, -100.0)
        If i != 6
            o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
            Tough(o[i])
            If i >= 7
                o[i].SetRestrained(true)
            EndIf
        EndIf
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 9
        Actor n = a[i]
        n.SetActorValue("Health", 400.0)
        n.RestoreActorValue("Health", 10000.0)
        n.ForceActorValue("HealRate", 0.0)
        i += 1
    EndWhile
    Utility.Wait(0.5)
    i = 0
    While i < 9
        Actor n = a[i]
        n.DamageActorValue("Health", n.GetActorValueMax("Health") * (1.0 - PotionFrom(i)))
        potions[i] = n.GetItemCount(PotionHealth)
        last[i] = n.GetActorValuePercentage("Health")
        drinks[i] = "from " + Num(last[i]) + " (" + potions[i] + " potions):"
        (n as VrmAt21ActorLog).MarkCasts()
        If i != 6
            Fight(n, o[i])
        EndIf
        i += 1
    EndWhile
    Float t0 = Now()
    While Now() - t0 < 40.0
        Float t = Now() - t0
        i = 0
        While i < 9
            Actor n = a[i]
            Int c = n.GetItemCount(PotionHealth)
            If c < potions[i]
                drinks[i] = drinks[i] + " drank@" + Num(t) + " at " + Num(last[i])
                potions[i] = c
            EndIf
            last[i] = n.GetActorValuePercentage("Health")
            i += 1
        EndWhile
        Utility.Wait(0.1)
    EndWhile
    String r = "a level 1 fighter with 3 healing potions, hurt; potions drunk @s from the fight, at the health fraction before (40 s):\n"
    i = 0
    While i < 9
        String setup = "fighting"
        If i == 6
            setup = "out of combat"
        ElseIf i >= 7
            setup = "the opponent restrained"
        EndIf
        Actor n = a[i]
        r += "  pen " + i + " (" + setup + "): " + drinks[i] + "; at the end " + Num(n.GetActorValuePercentage("Health")) + ", dead " + n.IsDead() + "; casts " + (n as VrmAt21ActorLog).TakeCasts() + "\n"
        i += 1
    EndWhile
    i = 0
    While i < 9
        a[i].StopCombat()
        Gone(a[i])
        If i != 6
            o[i].StopCombat()
            Gone(o[i])
        EndIf
        i += 1
    EndWhile
    SweepPens(IronSword)
    return r
EndFunction
