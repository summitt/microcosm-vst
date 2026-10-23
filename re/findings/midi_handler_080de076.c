// ==== FUN_080de076 @ 080de076 ====

void FUN_080de076(uint param_1,int param_2,int param_3,uint param_4)

{
  uint uVar1;
  uint uVar2;
  undefined4 *puVar3;
  float fVar4;
  int iVar5;
  int iVar6;
  undefined4 uVar7;
  bool bVar8;
  
  uVar1 = param_4 >> 6 & 0x3ff;
  fVar4 = i2f(param_4);
  fVar4 = f_div(fVar4,127.0);
  if (0xaf < param_1) {
    if (param_1 == 0xb0) {
      if ((param_2 == DAT_0800d108) || (DAT_0800d108 == 0)) {
        puVar3 = &DAT_11901270 + DAT_1190126c;
                    /* WARNING: Switch is manually overridden */
        for (uVar2 = 0; uVar2 < DAT_1190126c; uVar2 = uVar2 + 1) {
          if ((&DAT_11901270)[uVar2] == param_3) {
            puVar3 = (undefined4 *)(DAT_1190126c * 4 + 0x11901274 + uVar2 * 4);
            break;
          }
        }
        switch(*puVar3) {
        case 0x80de13a:
          FUN_080d58e2(&DAT_0800cdbc,0);
          FUN_080d6658(&DAT_0800cdbc,DAT_080040fc);
          switch(param_4) {
          case 0:
            FUN_080d9900(&DAT_0800cdbc,8,DAT_08004100);
            break;
          case 1:
            FUN_080d9900(&DAT_0800cdbc,0x20,DAT_08004100);
            break;
          case 2:
            FUN_080d9900(&DAT_0800cdbc,0x38,DAT_08004100);
            break;
          case 3:
            FUN_080d9900(&DAT_0800cdbc,0x58,DAT_08004100);
            break;
          case 4:
            FUN_080d9900(&DAT_0800cdbc,0x69,DAT_08004100);
            break;
          case 5:
            FUN_080d9900(&DAT_0800cdbc,0x7e,DAT_08004100);
          }
          break;
        case 0x80de166:
          FUN_080d6658(&DAT_0800cdbc,DAT_080040fc);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_080040fc);
          break;
        case 0x80de186:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004110);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004110);
          break;
        case 0x80de1a6:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004108);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004108);
          break;
        case 0x80de1c6:
          FUN_080d6658(&DAT_0800cdbc,DAT_0800410c);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_0800410c);
          break;
        case 0x80de1e6:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004100);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004100);
          break;
        case 0x80de206:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004104);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004104);
          break;
        case 0x80de226:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004114);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004114);
          break;
        case 0x80de246:
          FUN_080d6658(&DAT_0800cdbc,DAT_08004118);
          FUN_080d9900(&DAT_0800cdbc,param_4,DAT_08004118);
          break;
        case 0x80de266:
          FUN_080db556(&DAT_0800cdbc,fVar4);
          break;
        case 0x80de270:
          FUN_080db4d0(&DAT_0800cdbc,fVar4);
          break;
        case 0x80de27a:
          FUN_080db5ea(&DAT_0800cdbc,fVar4);
          break;
        case 0x80de284:
          if ((DAT_0800c7ae == '\0') && (DAT_0800c7af == '\0')) {
            bVar8 = f_lt(fVar4,0.5);
            if (bVar8) {
              bVar8 = f_lt(0.05,fVar4);
              if (bVar8) {
                fVar4 = f_sub(fVar4,0.05);
                fVar4 = f_mul(fVar4,0.75);
                fVar4 = f_div(fVar4,0.45);
                fVar4 = f_add(fVar4,0.25);
                FUN_080d8070(&DAT_0800cdbc,fVar4);
              }
              else {
                FUN_080d8070(&DAT_0800cdbc,0x3e800000);
              }
            }
            else {
              bVar8 = f_lt(0.5,fVar4);
              if ((bVar8) && (bVar8 = f_lt(fVar4,0.65), bVar8)) {
                FUN_080d8070(&DAT_0800cdbc,0x3f800000);
              }
              else {
                bVar8 = f_gt(fVar4,0.65);
                if (bVar8) {
                  bVar8 = f_lt(fVar4,0.85);
                  if (bVar8) {
                    fVar4 = f_sub(fVar4,0.65);
                    fVar4 = f_mul(fVar4,3.0);
                    fVar4 = f_div(fVar4,0.20000005);
                    fVar4 = f_add(fVar4,1.0);
                    FUN_080d8070(&DAT_0800cdbc,fVar4);
                  }
                  else {
                    FUN_080d8070(&DAT_0800cdbc,0x40800000);
                  }
                }
              }
            }
          }
          break;
        case 0x80de3c6:
          if ((DAT_0800c7ae == '\0') && (DAT_0800c7af == '\0')) {
            switch(param_4) {
            case 0:
              FUN_080d8070(&DAT_0800cdbc,0x3e800000);
              break;
            case 1:
              FUN_080d8070(&DAT_0800cdbc,0x3f000000);
              break;
            case 2:
              FUN_080d8070(&DAT_0800cdbc,0x3f800000);
              break;
            case 3:
              FUN_080d8070(&DAT_0800cdbc,0x40000000);
              break;
            case 4:
              FUN_080d8070(&DAT_0800cdbc,0x40800000);
            }
          }
          break;
        case 0x80de3e8:
          FUN_080d55aa(&DAT_0800cdbc,fVar4);
          break;
        case 0x80de3f2:
          fVar4 = f_mul(4.0,fVar4);
          iVar5 = f2i(fVar4);
          iVar6 = 0;
          if (-1 < iVar5) {
            iVar6 = (uint)(3 < iVar5) * 3 + (uint)(iVar5 < 4) * iVar5;
          }
                    /* WARNING: Could not recover jumptable at 0x080de426. Too many branches */
                    /* WARNING: Treating indirect jump as call */
          (*(code *)(&PTR_LAB_1190139c)[iVar6])(0);
          return;
        case 0x80de428:
          FUN_080d7f0a(&DAT_0800cdbc,fVar4);
          break;
        case 0x80de432:
          FUN_080d7e36(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de43e:
          if ((DAT_0800c7ae == '\0') && (DAT_0800c7af == '\0')) {
            FUN_080d7e68(&DAT_0800cdbc,uVar1 != 0);
          }
          break;
        case 0x80de458:
          FUN_080d7e82(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de464:
          FUN_080d7e9c(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de470:
          FUN_080d7eb6(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de47c:
          FUN_080d7ed0(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de488:
          FUN_080d7e36(&DAT_0800cdbc,1);
          if (DAT_080114c4 == '\0') {
            if (DAT_0800d474 == '\x01') {
              FUN_080d7734(&DAT_0800cdbc,2,DAT_0800d0ac);
            }
            FUN_080d815e(&DAT_0800cdbc);
          }
          break;
        case 0x80de4b6:
          FUN_080d7e36(&DAT_0800cdbc,1);
          iVar6 = FUN_11a089fe(&DAT_0800c480);
          puVar3 = &DAT_119013c8 + DAT_119013c4;
                    /* WARNING: Switch is manually overridden */
          for (uVar1 = 0; uVar1 < DAT_119013c4; uVar1 = uVar1 + 1) {
            if ((&DAT_119013c8)[uVar1] == iVar6) {
              puVar3 = (undefined4 *)(DAT_119013c4 * 4 + 0x119013cc + uVar1 * 4);
              break;
            }
          }
          switch(*puVar3) {
          case 0x80de62a:
            FUN_080d5c90(&DAT_0800cdbc,0,0);
          }
          break;
        case 0x80de4de:
          FUN_080d81b0(&DAT_0800cdbc);
          break;
        case 0x80de4e6:
          FUN_080d7ca4(&DAT_0800cdbc,0xf);
          break;
        case 0x80de4f0:
          FUN_080d83b4(&DAT_0800cdbc);
          break;
        case 0x80de4f8:
          FUN_080d8348(&DAT_0800cdbc);
          break;
        case 0x80de500:
          FUN_080d999a(&DAT_0800cdbc);
          break;
        case 0x80de508:
          uVar7 = FUN_080d5a6e(&DAT_0800cdbc);
          FUN_080da8fa(&DAT_0800cdbc,uVar7);
          break;
        case 0x80de518:
          FUN_080db372(&DAT_0800cdbc,uVar1 != 0,0);
          break;
        case 0x80de526:
          FUN_080d7be0(&DAT_0800cdbc,uVar1 != 0);
          break;
        case 0x80de532:
          FUN_080da39e(&DAT_0800cdbc);
          break;
        case 0x80de53a:
          if (uVar1 == 0) {
            FUN_080dc198(&DAT_0800cdbc);
          }
          else {
            FUN_080dbeec(&DAT_0800cdbc);
          }
        }
      }
    }
    else if (((param_1 == 0xc0) && (param_3 < 0x3c)) &&
            ((param_2 == DAT_0800d108 || (DAT_0800d108 == 0)))) {
      FUN_080d5bd6(&DAT_0800cdbc,param_3 + 0x80);
      DAT_0800d8f4 = DAT_0800d8d2;
    }
  }
  return;
}



